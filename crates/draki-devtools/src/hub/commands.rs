//! Atomic host command queue and structured dispatch errors for [`super::DevToolsHub`].
//!
//! Guarantees send-before-commit ordering: shadow state is mutated only after the command has been
//! accepted onto the bounded host UI channel (`COMMAND_CHANNEL_CAPACITY`), preventing silent
//! command drops and phantom state divergence when the channel is full or closed.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

use crate::protocol::DevToolsCommand;
use crate::sync::lock_or_recover;

/// Bounded capacity of the host command channel drained by the native UI engine.
pub const COMMAND_CHANNEL_CAPACITY: usize = 256;

/// Error returned when a DevTools command cannot be enqueued onto the host UI channel.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandDispatchError {
    /// The bounded host command queue (`COMMAND_CHANNEL_CAPACITY`) is full because the UI engine
    /// has not drained pending commands yet.
    #[error("devtools host command queue is full (capacity {capacity})")]
    QueueFull { capacity: usize },
    /// The host command queue has been closed and no longer accepts commands.
    #[error("devtools host command queue is closed")]
    QueueClosed,
}

struct CommandQueueState {
    rx: Option<flume::Receiver<(u64, DevToolsCommand)>>,
    deferred: VecDeque<(u64, DevToolsCommand)>,
}

pub(super) struct CommandDispatcher {
    next_cmd_id: AtomicU64,
    cmd_tx: flume::Sender<(u64, DevToolsCommand)>,
    queue: Mutex<CommandQueueState>,
}

impl CommandDispatcher {
    pub(super) fn new() -> Self {
        let (cmd_tx, cmd_rx) = flume::bounded(COMMAND_CHANNEL_CAPACITY);
        Self {
            next_cmd_id: AtomicU64::new(1),
            cmd_tx,
            queue: Mutex::new(CommandQueueState {
                rx: Some(cmd_rx),
                deferred: VecDeque::new(),
            }),
        }
    }

    /// Atomically enqueues `cmd` onto the bounded host channel and invokes `commit_shadow_state`
    /// only when enqueue succeeds.
    ///
    /// Holding `queue` across both `try_send` and `commit_shadow_state` enforces two invariants:
    /// 1. If the queue (including window-deferred items) is full or closed, `commit_shadow_state`
    ///    never runs — eliminating phantom state divergence.
    /// 2. Concurrent callers commit shadow state in the exact sequence order their commands enter
    ///    `cmd_tx`.
    pub(super) fn try_enqueue_then_commit<F>(
        &self,
        cmd: DevToolsCommand,
        commit_shadow_state: F,
    ) -> Result<u64, CommandDispatchError>
    where
        F: FnOnce(&DevToolsCommand),
    {
        let queue = lock_or_recover(&self.queue);
        let Some(ref rx) = queue.rx else {
            return Err(CommandDispatchError::QueueClosed);
        };
        if queue.deferred.len().saturating_add(rx.len()) >= COMMAND_CHANNEL_CAPACITY {
            return Err(CommandDispatchError::QueueFull {
                capacity: COMMAND_CHANNEL_CAPACITY,
            });
        }

        let cmd_id = self.next_cmd_id.fetch_add(1, Ordering::AcqRel);
        match self.cmd_tx.try_send((cmd_id, cmd.clone())) {
            Ok(()) => {
                commit_shadow_state(&cmd);
                Ok(cmd_id)
            }
            Err(flume::TrySendError::Full(_)) => Err(CommandDispatchError::QueueFull {
                capacity: COMMAND_CHANNEL_CAPACITY,
            }),
            Err(flume::TrySendError::Disconnected(_)) => Err(CommandDispatchError::QueueClosed),
        }
    }

    pub(super) fn close(&self) {
        let mut queue = lock_or_recover(&self.queue);
        queue.rx = None;
        queue.deferred.clear();
    }

    pub(super) fn is_closed(&self) -> bool {
        lock_or_recover(&self.queue).rx.is_none() || self.cmd_tx.is_disconnected()
    }

    pub(super) fn has_pending(&self) -> bool {
        let queue = lock_or_recover(&self.queue);
        !queue.deferred.is_empty() || queue.rx.as_ref().is_some_and(|rx| !rx.is_empty())
    }

    pub(super) fn pending_len(&self) -> usize {
        let queue = lock_or_recover(&self.queue);
        queue
            .deferred
            .len()
            .saturating_add(queue.rx.as_ref().map_or(0, flume::Receiver::len))
    }

    pub(super) fn drain_all(&self) -> (Vec<u64>, Vec<DevToolsCommand>) {
        let drained: Vec<(u64, DevToolsCommand)> = {
            let mut queue = lock_or_recover(&self.queue);
            let mut out: Vec<(u64, DevToolsCommand)> = queue.deferred.drain(..).collect();
            if let Some(ref rx) = queue.rx {
                out.extend(rx.try_iter());
            }
            out
        };
        let mut ids = Vec::with_capacity(drained.len());
        let mut cmds = Vec::with_capacity(drained.len());
        for (id, cmd) in drained {
            ids.push(id);
            cmds.push(cmd);
        }
        (ids, cmds)
    }

    pub(super) fn drain_for_window(
        &self,
        matches_window: impl Fn(&DevToolsCommand) -> bool,
    ) -> (Vec<u64>, Vec<DevToolsCommand>) {
        let mut queue = lock_or_recover(&self.queue);
        let mut queued: Vec<(u64, DevToolsCommand)> = queue.deferred.drain(..).collect();
        if let Some(ref rx) = queue.rx {
            queued.extend(rx.try_iter());
        }
        let mut mine_ids = Vec::new();
        let mut mine_cmds = Vec::new();
        let mut deferred = VecDeque::new();
        for (cmd_id, cmd) in queued {
            if matches_window(&cmd) {
                mine_ids.push(cmd_id);
                mine_cmds.push(cmd);
            } else {
                deferred.push_back((cmd_id, cmd));
            }
        }
        queue.deferred = deferred;
        (mine_ids, mine_cmds)
    }
}
