//! Stack-safety primitives inspired by Tokio's automatic large-future boxing.
//!
//! In unoptimized Rust Debug builds (`opt-level = 0`), LLVM does not overlap
//! sibling stack slots inside async state machines or polling functions. Boxing
//! futures whose static size exceeds [`BOX_FUTURE_THRESHOLD`] keeps executor
//! frames small without imposing heap allocation overhead on small futures.

use std::future::Future;
use std::pin::Pin;

/// Byte-size threshold above which futures are automatically heap-boxed with
/// `Box::pin`, matching Tokio's `BOX_FUTURE_THRESHOLD` (2 KiB in Debug,
/// 16 KiB in Release).
#[cfg(debug_assertions)]
pub const BOX_FUTURE_THRESHOLD: usize = 2048;

/// Byte-size threshold above which futures are automatically heap-boxed with
/// `Box::pin` in optimized builds.
#[cfg(not(debug_assertions))]
pub const BOX_FUTURE_THRESHOLD: usize = 16_384;

/// Returns `true` when `F` exceeds [`BOX_FUTURE_THRESHOLD`] and should be
/// heap-boxed via [`box_pin_future`].
#[inline(always)]
pub const fn should_box_future<F>() -> bool {
    std::mem::size_of::<F>() > BOX_FUTURE_THRESHOLD
}

/// Cold `#[inline(never)]` boxing boundary so `Box::pin` temporaries never spill
/// into the caller's Debug stack frame.
#[inline(never)]
#[cold]
pub fn box_pin_future<F: Future>(future: F) -> Pin<Box<F>> {
    Box::pin(future)
}

/// Dispatches `future` inline when `size_of::<F>() <= BOX_FUTURE_THRESHOLD`,
/// or heap-boxes it via `Box::pin` when larger.
///
/// Because [`should_box_future`] is a `const fn`, optimized builds fold away
/// the untaken branch completely with zero runtime cost.
#[inline]
pub fn with_boxed_future_if_large<F: Future, R>(
    future: F,
    on_inline: impl FnOnce(F) -> R,
    on_boxed: impl FnOnce(Pin<Box<F>>) -> R,
) -> R {
    if should_box_future::<F>() {
        on_boxed(box_pin_future(future))
    } else {
        on_inline(future)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};

    /// Deterministic-size future yielding `Pending` once before returning `Ready(sum)`.
    struct TwoStepSizedFuture<const N: usize> {
        yielded: bool,
        payload: [u8; N],
    }

    impl<const N: usize> Future for TwoStepSizedFuture<N> {
        type Output = usize;

        fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
            let this = self.get_mut();
            if !this.yielded {
                this.yielded = true;
                return Poll::Pending;
            }
            Poll::Ready(this.payload.iter().map(|&b| usize::from(b)).sum())
        }
    }

    fn poll_two_steps<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        assert!(
            matches!(pinned.as_mut().poll(&mut cx), Poll::Pending),
            "first poll must return Pending"
        );
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("second poll unexpectedly returned Pending"),
        }
    }

    #[test]
    fn threshold_matches_spec_and_boxes_strictly_above_exact_boundary() {
        #[cfg(debug_assertions)]
        assert_eq!(BOX_FUTURE_THRESHOLD, 2048);
        #[cfg(not(debug_assertions))]
        assert_eq!(BOX_FUTURE_THRESHOLD, 16_384);

        assert!(!should_box_future::<()>());
        assert!(!should_box_future::<[u8; BOX_FUTURE_THRESHOLD]>());
        assert!(should_box_future::<[u8; BOX_FUTURE_THRESHOLD + 1]>());

        // Exact boundary: size == BOX_FUTURE_THRESHOLD stays inline (1 byte `bool` + N-1 payload)
        const EXACT_INLINE_PAYLOAD: usize = BOX_FUTURE_THRESHOLD - 1;
        assert_eq!(
            std::mem::size_of::<TwoStepSizedFuture<EXACT_INLINE_PAYLOAD>>(),
            BOX_FUTURE_THRESHOLD
        );
        let (was_boxed_at, sum_at) = with_boxed_future_if_large(
            TwoStepSizedFuture {
                yielded: false,
                payload: [2u8; EXACT_INLINE_PAYLOAD],
            },
            |f| (false, poll_two_steps(f)),
            |boxed| (true, poll_two_steps(boxed)),
        );
        assert!(
            !was_boxed_at,
            "future with size == BOX_FUTURE_THRESHOLD must stay inline"
        );
        assert_eq!(sum_at, EXACT_INLINE_PAYLOAD * 2);

        // Exact boundary + 1: size == BOX_FUTURE_THRESHOLD + 1 heap-boxes into pointer-sized Pin<Box<F>>
        const EXACT_BOXED_PAYLOAD: usize = BOX_FUTURE_THRESHOLD;
        assert_eq!(
            std::mem::size_of::<TwoStepSizedFuture<EXACT_BOXED_PAYLOAD>>(),
            BOX_FUTURE_THRESHOLD + 1
        );
        let (was_boxed_over, sum_over) = with_boxed_future_if_large(
            TwoStepSizedFuture {
                yielded: false,
                payload: [3u8; EXACT_BOXED_PAYLOAD],
            },
            |f| (false, poll_two_steps(f)),
            |boxed| {
                assert_eq!(std::mem::size_of_val(&boxed), std::mem::size_of::<usize>());
                (true, poll_two_steps(boxed))
            },
        );
        assert!(
            was_boxed_over,
            "future with size == BOX_FUTURE_THRESHOLD + 1 must be boxed"
        );
        assert_eq!(sum_over, EXACT_BOXED_PAYLOAD * 3);
    }
}
