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

fn click(cx: &mut VisualTestContext, selector: &str) {
    let selector: &'static str = selector.to_owned().leak();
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

    // From any page, `/` opens the Processes page with the filter ready.
    cx.simulate_keystrokes("/");
    assert!(focused(cx));
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Processes);
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "");

    // With the filter focused, `/` is just a character.
    cx.simulate_input("fire/");
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "fire/");
    click(cx, "nav Overview");
    assert!(!focused(cx));
    cx.simulate_keystrokes("/");
    assert!(focused(cx));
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

#[gpui::test]
fn every_page_opens_from_the_sidebar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for (name, page) in [
        ("Processes", Page::Processes),
        ("CPU", Page::Cpu),
        ("Memory", Page::Memory),
        ("GPU", Page::Gpu),
        ("Disks", Page::Disks),
        ("Network", Page::Network),
        ("Sensors", Page::Sensors),
        ("Settings", Page::Settings),
        ("Overview", Page::Overview),
    ] {
        click(cx, &format!("nav {name}"));
        assert_eq!(cx.read(|cx| view.read(cx).page()), page);
    }
    // A summary card leads to its page.
    click(cx, "stat Memory");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Memory);
}

#[gpui::test]
fn settings_choose_the_accent(cx: &mut TestAppContext) {
    use kounter::settings::Accent;
    let (view, cx) = open(cx);
    click(cx, "nav Settings");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Settings);
    click(cx, "chip Plasma accent");
    assert_eq!(cx.read(|cx| view.read(cx).accent_setting()), Accent::System);
    // Without a Plasma accent to follow, Kounter's own stays.
    assert_eq!(kounter::theme::accent(), kounter::theme::ACCENT_CPU);
    click(cx, "chip Kounter blue");
    assert_eq!(
        cx.read(|cx| view.read(cx).accent_setting()),
        Accent::Kounter
    );
}

// ---------------------------------------------------------------------------------------------
// The Processes screen

use kounter::client::{Detail, Status};
use kounter::ui::processes_pane::Pane;
use kounter_proto::ProcessInfo;

fn process(pid: u32, ppid: u32, name: &str, cpu: f64) -> ProcessInfo {
    ProcessInfo {
        pid,
        ppid,
        // SAFETY: getuid has no preconditions.
        uid: unsafe { libc::getuid() },
        name: name.to_owned(),
        state: b'S',
        cpu,
        memory: 1 << 20,
        gpu: -1.0,
        disk: 0.0,
        threads: 1,
        app: String::new(),
    }
}

fn detail(p: &ProcessInfo) -> Detail {
    Detail {
        pid: p.pid,
        ppid: p.ppid,
        uid: p.uid,
        name: p.name.clone(),
        state: b'S',
        tids: vec![p.pid],
        start_time: Some(1),
        ..Detail::default()
    }
}

fn open_processes(
    cx: &mut TestAppContext,
    list: Vec<ProcessInfo>,
) -> (gpui::Entity<Kounter>, &mut VisualTestContext) {
    let (view, cx) = open(cx);
    click(cx, "nav Processes");
    view.update(cx, |v, cx| v.show(list, None, cx));
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn inspector_follows_selection_and_gives_the_table_its_width_back(cx: &mut TestAppContext) {
    let (view, cx) = open_processes(cx, vec![process(10, 1, "editor", 5.0)]);
    let window = cx.update(|window, _| window.window_handle());
    cx.simulate_window_resize(window, gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();
    let width = |cx: &mut VisualTestContext| cx.debug_bounds("process list").unwrap().size.width;
    let full = width(cx);
    assert!(cx.debug_bounds("inspector").is_none());
    click(cx, "process 10");
    assert!(cx.debug_bounds("inspector").is_some());
    assert!(width(cx) < full);
    click(cx, "close inspector");
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), None);
    assert_eq!(width(cx), full);
    click(cx, "process 10");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("inspector").is_none());
    assert_eq!(width(cx), full);
}

#[gpui::test]
fn tree_expands_and_views_switch(cx: &mut TestAppContext) {
    let list = vec![
        process(10, 1, "editor", 5.0),
        process(11, 10, "helper", 4.0),
        process(20, 1, "shell", 2.0),
    ];
    let (view, cx) = open_processes(cx, list);
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
    assert_eq!(rows(cx), vec![10, 20]);

    click(cx, "toggle 10");
    assert_eq!(rows(cx), vec![10, 11, 20]);

    click(cx, "chip Flat");
    assert_eq!(rows(cx), vec![10, 11, 20]);
    click(cx, "chip Apps only");
    assert!(rows(cx).is_empty());
    click(cx, "chip Tree");
    click(cx, "toggle 10");
    assert_eq!(rows(cx), vec![10, 20]);

    click(cx, "nav Overview");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
}

#[gpui::test]
fn rows_hold_still_under_the_pointer(cx: &mut TestAppContext) {
    let (view, cx) = open_processes(cx, vec![process(10, 1, "a", 5.0), process(20, 1, "b", 2.0)]);
    click(cx, "process 20");
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), Some(20));

    // The pointer is over the table (the click left it there): b overtakes a, but the rows
    // stay put until the pointer leaves.
    view.update(cx, |v, cx| {
        v.show(
            vec![process(10, 1, "a", 1.0), process(20, 1, "b", 9.0)],
            None,
            cx,
        )
    });
    cx.run_until_parked();
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
    assert_eq!(rows(cx), vec![10, 20]);

    cx.simulate_mouse_move(
        gpui::point(gpui::px(5.), gpui::px(5.)),
        None,
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(rows(cx), vec![20, 10]);
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), Some(20));
}

/// editor (10) → helper (11); shell (20).
fn editor_and_shell() -> [ProcessInfo; 3] {
    [
        process(10, 1, "editor", 5.0),
        process(11, 10, "helper", 4.0),
        process(20, 1, "shell", 2.0),
    ]
}

#[gpui::test]
fn the_filter_shows_the_list_fetched_with_it(cx: &mut TestAppContext) {
    let [editor, helper, shell] = editor_and_shell();
    let all = vec![editor.clone(), helper.clone(), shell];
    let (view, cx) = open_processes(cx, all.clone());
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
    assert_eq!(rows(cx), vec![10, 20]);

    // Typing doesn't open up the unfiltered list.
    cx.simulate_keystrokes("/");
    cx.simulate_input("help");
    assert_eq!(rows(cx), vec![10, 20]);

    // The list for the filter opens up to show every match.
    view.update(cx, |v, cx| v.show(vec![editor, helper], None, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), vec![10, 11]);

    // A list fetched before the filter changed (a tick that was under way) is dropped.
    view.update(cx, |v, cx| {
        v.set_data(
            Data {
                status: Status::Running,
                processes: all,
                ..Data::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(rows(cx), vec![10, 11]);
}

#[gpui::test]
fn the_filter_replaces_rows_held_under_the_pointer(cx: &mut TestAppContext) {
    let [editor, helper, shell] = editor_and_shell();
    let (view, cx) = open_processes(cx, vec![editor.clone(), helper.clone(), shell.clone()]);
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));

    // The pointer stays over the table (the click leaves it there), which holds its rows still.
    click(cx, "process 20");
    let mut busier = shell;
    busier.cpu = 9.0;
    view.update(cx, |v, cx| {
        v.show(vec![editor.clone(), helper.clone(), busier], None, cx)
    });
    cx.run_until_parked();
    assert_eq!(rows(cx), vec![10, 20]);

    // The list for a new filter replaces them anyway, rather than showing shell as exited.
    cx.simulate_keystrokes("/");
    cx.simulate_input("help");
    // GPUI ends hover on a key press until the mouse moves: move it, as a user would while
    // the list for the new filter is on its way.
    let over = cx
        .debug_bounds("process 20")
        .expect("row 20 drawn")
        .center();
    cx.simulate_mouse_move(over, None, Modifiers::none());
    cx.run_until_parked();
    view.update(cx, |v, cx| v.show(vec![editor, helper], None, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), vec![10, 11]);
}

#[gpui::test]
fn end_process_asks_first_then_sends_sigterm(cx: &mut TestAppContext) {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let me = process(child.id(), 1, "sleep", 0.0);
    let (view, cx) = open_processes(cx, vec![me.clone()]);
    view.update(cx, |v, cx| {
        v.select(me.pid, false, cx);
        v.show(vec![me.clone()], Some(detail(&me)), cx);
    });
    cx.run_until_parked();

    click(cx, "button end");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmEnd);
    click(cx, "button cancel");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::Buttons);
    assert!(
        child.try_wait().unwrap().is_none(),
        "cancel must not end it"
    );

    click(cx, "button end");
    click(cx, "button confirm");
    let status = child.wait().unwrap();
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(libc::SIGTERM)
    );
}

#[gpui::test]
fn delete_and_enter_end_the_selected_process(cx: &mut TestAppContext) {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let me = process(child.id(), 1, "sleep", 0.0);
    let (view, cx) = open_processes(cx, vec![me.clone()]);
    click(cx, &format!("process {}", me.pid));
    view.update(cx, |v, cx| v.show(vec![me.clone()], Some(detail(&me)), cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("delete");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmEnd);
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::Buttons);
    cx.simulate_keystrokes("delete enter");
    let status = child.wait().unwrap();
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(libc::SIGTERM)
    );
}
