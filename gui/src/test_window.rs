//! Opening a window in a test. `gpui_kit::open_window` opens the window on a
//! later turn of the event loop and returns a task; a test needs the window
//! now, so [`open`] runs the loop until the task is done.

use gpui_kit::{AnyWindowHandle, App, Entity, Render, TestAppContext, Window, WindowOptions};

/// Open a window through the production entry point (the kit's `Root` around
/// the view) and return its handle and view. Runs the test's event loop until
/// it parks, so other ready tasks run too.
pub(crate) fn open<V: Render>(
    cx: &mut TestAppContext,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    let task = cx.update(|cx| gpui_kit::open_window(options, cx, build));
    cx.run_until_parked();
    ready(task).expect("open the test window")
}

/// The output of a task that already ran to completion.
fn ready<T: 'static>(task: gpui_kit::Task<T>) -> T {
    use std::future::Future as _;
    let mut task = std::pin::pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("the window did not open while the loop ran"),
    }
}
