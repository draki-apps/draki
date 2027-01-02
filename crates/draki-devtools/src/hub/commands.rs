//! Atomic host command queue and structured dispatch errors for [`super::DevToolsHub`].
//!
//! Guarantees send-before-commit ordering: shadow state is mutated only after the command has been
//! accepted onto the bounded host UI queue (`COMMAND_CHANNEL_CAPACITY`), preventing silent command
//! drops and phantom state divergence when the queue is full or closed, while performing zero heap
//! allocations while dormant.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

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
    closed: bool,
    items: VecDeque<(u64, DevToolsCommand)>,
}

pub(super) struct CommandDispatcher {
    next_cmd_id: AtomicU64,
    pending_count: AtomicUsize,
    closed: AtomicBool,
    queue: Mutex<CommandQueueState>,
}

impl CommandDispatcher {
    pub(super) fn new() -> Self {
        Self {
            next_cmd_id: AtomicU64::new(1),
            pending_count: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            queue: Mutex::new(CommandQueueState {
                closed: false,
                items: VecDeque::new(),
            }),
        }
    }

    /// Atomically enqueues `cmd` onto the bounded host queue and invokes `commit_shadow_state`
    /// only when enqueue succeeds.
    ///
    /// Holding `queue` across both enqueue and `commit_shadow_state` enforces two invariants:
    /// 1. If the queue (including window-deferred items) is full or closed, `commit_shadow_state`
    ///    never runs — eliminating phantom state divergence.
    /// 2. Concurrent callers commit shadow state in the exact sequence order their commands enter
    ///    the queue.
    pub(super) fn try_enqueue_then_commit<F>(
        &self,
        cmd: DevToolsCommand,
        commit_shadow_state: F,
    ) -> Result<u64, CommandDispatchError>
    where
        F: FnOnce(&DevToolsCommand),
    {
        let mut queue = lock_or_recover(&self.queue);
        if queue.closed {
            return Err(CommandDispatchError::QueueClosed);
        }
        if queue.items.len() >= COMMAND_CHANNEL_CAPACITY {
            return Err(CommandDispatchError::QueueFull {
                capacity: COMMAND_CHANNEL_CAPACITY,
            });
        }

        let cmd_id = self.next_cmd_id.fetch_add(1, Ordering::AcqRel);
        commit_shadow_state(&cmd);
        queue.items.push_back((cmd_id, cmd));
        self.pending_count
            .store(queue.items.len(), Ordering::Release);
        Ok(cmd_id)
    }

    pub(super) fn close(&self) {
        let mut queue = lock_or_recover(&self.queue);
        queue.closed = true;
        queue.items.clear();
        self.pending_count.store(0, Ordering::Release);
        self.closed.store(true, Ordering::Release);
    }

    #[inline]
    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    #[inline]
    pub(super) fn has_pending(&self) -> bool {
        self.pending_count.load(Ordering::Acquire) > 0
    }

    #[inline]
    pub(super) fn pending_len(&self) -> usize {
        self.pending_count.load(Ordering::Acquire)
    }

    pub(super) fn drain_all(&self) -> (Vec<u64>, Vec<DevToolsCommand>) {
        if !self.has_pending() {
            return (Vec::new(), Vec::new());
        }
        let mut queue = lock_or_recover(&self.queue);
        let len = queue.items.len();
        let mut ids = Vec::with_capacity(len);
        let mut cmds = Vec::with_capacity(len);
        for (id, cmd) in queue.items.drain(..) {
            ids.push(id);
            cmds.push(cmd);
        }
        self.pending_count.store(0, Ordering::Release);
        (ids, cmds)
    }

    pub(super) fn drain_for_window(
        &self,
        matches_window: impl Fn(&DevToolsCommand) -> bool,
    ) -> (Vec<u64>, Vec<DevToolsCommand>) {
        if !self.has_pending() {
            return (Vec::new(), Vec::new());
        }
        let mut queue = lock_or_recover(&self.queue);
        let mut mine_ids = Vec::new();
        let mut mine_cmds = Vec::new();
        let mut deferred = VecDeque::new();
        for (cmd_id, cmd) in queue.items.drain(..) {
            if matches_window(&cmd) {
                mine_ids.push(cmd_id);
                mine_cmds.push(cmd);
            } else {
                deferred.push_back((cmd_id, cmd));
            }
        }
        queue.items = deferred;
        self.pending_count
            .store(queue.items.len(), Ordering::Release);
        (mine_ids, mine_cmds)
    }
}
