//! Keyboard and mouse on the real view, through GPUI's test platform (no window on screen).

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use kounter::client::Data;
use kounter::ui::{Kounter, Page, Range};

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Kounter>, &mut VisualTestContext) {
    cx.update(kounter::init);
    let (view, cx) =
        cx.add_window_view(|window, cx| Kounter::with_data(Data::default(), window, cx));
    cx.run_until_parked();
    (view, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing drawn for {selector:?}"));
    let at = bounds.center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn slash_focuses_the_filter_and_then_types(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).filter_focused(window, cx))
    };
    assert!(!focused(cx));

    cx.simulate_keystrokes("/");
    assert!(focused(cx));
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "");

    // With the filter focused, `/` is just a character.
    cx.simulate_input("fire/");
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "fire/");
}

#[gpui::test]
fn sidebar_and_range_respond_to_clicks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);

    click(cx, "range 1 h");
    assert_eq!(cx.read(|cx| view.read(cx).range()), Range::Hour);
    click(cx, "range 5 min");
    assert_eq!(cx.read(|cx| view.read(cx).range()), Range::FiveMinutes);

    click(cx, "nav Memory");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Memory);
    click(cx, "nav Overview");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
}
