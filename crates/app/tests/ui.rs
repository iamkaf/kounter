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

fn choose(cx: &mut VisualTestContext, menu: &str, index: usize) {
    click(cx, menu);
    for _ in 0..=index {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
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
fn tabs_and_range_respond_to_clicks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);

    choose(cx, "time range", 2);
    assert_eq!(cx.read(|cx| view.read(cx).range()), Range::Hour);
    choose(cx, "time range", 1);
    assert_eq!(cx.read(|cx| view.read(cx).range()), Range::FiveMinutes);

    choose(cx, "hardware menu", 1);
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Memory);
    click(cx, "nav Overview");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
}

#[gpui::test]
fn every_page_opens_from_the_tabs(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for (i, (name, page)) in [
        ("Processes", Page::Processes),
        ("CPU", Page::Cpu),
        ("Memory", Page::Memory),
        ("GPU", Page::Gpu),
        ("Disks", Page::Disks),
        ("Network", Page::Network),
        ("Sensors", Page::Sensors),
        ("Settings", Page::Settings),
        ("Overview", Page::Overview),
    ]
    .into_iter()
    .enumerate()
    {
        if (1..=6).contains(&i) {
            choose(cx, "hardware menu", i - 1);
        } else {
            click(cx, &format!("nav {name}"));
        }
        assert_eq!(cx.read(|cx| view.read(cx).page()), page);
    }
    // A metric label leads to its page.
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
    assert_eq!(rows(cx), vec![10, 11, 20]);
    click(cx, "view tree");
    assert_eq!(rows(cx), vec![10, 20]);

    click(cx, "toggle 10");
    assert_eq!(rows(cx), vec![10, 11, 20]);

    click(cx, "view flat");
    assert_eq!(rows(cx), vec![10, 11, 20]);
    click(cx, "view apps");
    assert!(rows(cx).is_empty());
    click(cx, "view tree");
    click(cx, "toggle 10");
    assert_eq!(rows(cx), vec![10, 20]);

    click(cx, "nav Overview");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
}

#[gpui::test]
fn pause_holds_the_list_and_search_resumes_it(cx: &mut TestAppContext) {
    let [editor, helper, shell] = editor_and_shell();
    let (view, cx) = open_processes(cx, vec![editor]);
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
    click(cx, "pause list");
    view.update(cx, |v, cx| v.show(vec![helper.clone()], None, cx));
    assert_eq!(rows(cx), vec![10]);
    cx.simulate_keystrokes("space");
    view.update(cx, |v, cx| v.show(vec![helper], None, cx));
    assert_eq!(rows(cx), vec![11]);
    cx.simulate_keystrokes("space /");
    cx.simulate_input("shell");
    view.update(cx, |v, cx| v.show(vec![shell], None, cx));
    assert_eq!(rows(cx), vec![20]);
    cx.simulate_keystrokes("escape");
    view.update(cx, |v, cx| v.show(editor_and_shell().into(), None, cx));
    click(cx, "pause list");
    click(cx, "nav Overview");
    click(cx, "nav Processes");
    view.update(cx, |v, cx| v.show(vec![], None, cx));
    assert!(rows(cx).is_empty());
}

#[gpui::test]
fn search_opens_only_current_results_and_escape_clears(cx: &mut TestAppContext) {
    let [editor, _, shell] = editor_and_shell();
    let (view, cx) = open_processes(cx, vec![editor]);
    let selected = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).selected_process(cx));
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("shell");
    cx.simulate_keystrokes("enter");
    assert_eq!(selected(cx), None);
    view.update(cx, |v, cx| v.show(vec![shell], None, cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(selected(cx), Some(20));
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("editor");
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "editor");
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.read(|cx| view.read(cx).filter_text(cx)), "");
    assert!(!cx.update(|w, cx| view.read(cx).filter_focused(w, cx)));
    assert_eq!(selected(cx), None);
}

#[gpui::test]
fn live_sort_keeps_selection_on_the_same_pid(cx: &mut TestAppContext) {
    let (view, cx) = open_processes(cx, vec![process(10, 1, "a", 5.0), process(20, 1, "b", 2.0)]);
    click(cx, "process 20");
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), Some(20));

    // Leave the pointer over the table as b overtakes a.
    view.update(cx, |v, cx| {
        v.show(
            vec![process(10, 1, "a", 1.0), process(20, 1, "b", 9.0)],
            None,
            cx,
        )
    });
    cx.run_until_parked();
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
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
    click(cx, "view tree");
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
fn a_tick_during_a_click_never_selects_the_replacement_row(cx: &mut TestAppContext) {
    let (view, cx) = open_processes(cx, vec![process(10, 1, "a", 5.), process(20, 1, "b", 2.)]);
    let at = cx.debug_bounds("process 20").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    view.update(cx, |v, cx| {
        v.show(
            vec![process(10, 1, "a", 1.), process(20, 1, "b", 9.)],
            None,
            cx,
        )
    });
    cx.run_until_parked();
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_ne!(cx.read(|cx| view.read(cx).selected_process(cx)), Some(10));
}

#[gpui::test]
fn end_confirmation_cannot_follow_a_reused_pid(cx: &mut TestAppContext) {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let editor = process(child.id(), 1, "editor", 5.);
    let (view, cx) = open_processes(cx, vec![editor.clone()]);
    click(cx, &format!("process {}", editor.pid));
    view.update(cx, |v, cx| {
        v.show(vec![editor.clone()], Some(detail(&editor)), cx)
    });
    cx.run_until_parked();
    click(cx, "button end");
    assert!(cx.debug_bounds("button confirm").is_some());
    view.update(cx, |v, cx| {
        v.show(vec![editor.clone()], Some(detail(&editor)), cx)
    });
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmEnd);

    // While hidden, another process of ours got the same PID.
    let worker = process(editor.pid, 1, "worker", 5.);
    let mut replacement = detail(&worker);
    replacement.start_time = Some(2);
    view.update(cx, |v, cx| v.show(vec![worker], Some(replacement), cx));
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::Buttons);
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), None);
    assert!(cx.debug_bounds("button confirm").is_none());
    cx.simulate_keystrokes("enter");
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    child.wait().unwrap();
}

#[gpui::test]
fn end_confirmation_closes_on_exit(cx: &mut TestAppContext) {
    let editor = process(10, 1, "editor", 5.);
    let (view, cx) = open_processes(cx, vec![editor.clone()]);
    click(cx, "process 10");
    view.update(cx, |v, cx| {
        v.show(vec![editor.clone()], Some(detail(&editor)), cx)
    });
    cx.simulate_keystrokes("delete");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmEnd);

    view.update(cx, |v, cx| v.show(vec![], None, cx));
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::Buttons);
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), None);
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

#[gpui::test]
fn delete_escalates_to_force_quit_when_end_is_ignored(cx: &mut TestAppContext) {
    // A shell that ignores SIGTERM, so "End" leaves it running.
    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; while :; do sleep 1; done"])
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let me = process(child.id(), 1, "sh", 0.0);
    let (view, cx) = open_processes(cx, vec![me.clone()]);
    click(cx, &format!("process {}", me.pid));
    view.update(cx, |v, cx| v.show(vec![me.clone()], Some(detail(&me)), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("delete enter");
    std::thread::sleep(std::time::Duration::from_millis(3100));
    view.update(cx, |v, cx| v.show(vec![me.clone()], Some(detail(&me)), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmKill);
    cx.simulate_keystrokes("enter");
    let status = child.wait().unwrap();
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(libc::SIGKILL)
    );
}

#[gpui::test]
fn suspend_asks_first_and_is_not_offered_for_the_compositor(cx: &mut TestAppContext) {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let me = process(child.id(), 1, "sleep", 0.0);
    let (view, cx) = open_processes(cx, vec![me.clone()]);
    click(cx, &format!("process {}", me.pid));
    view.update(cx, |v, cx| v.show(vec![me.clone()], Some(detail(&me)), cx));
    cx.run_until_parked();
    click(cx, "button suspend");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmSuspend);
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::Buttons);
    let _ = child.kill();
    let _ = child.wait();

    let mut kwin = process(child.id(), 1, "kwin_wayland", 0.0);
    kwin.pid = child.id();
    view.update(cx, |v, cx| {
        v.show(vec![kwin.clone()], Some(detail(&kwin)), cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("button suspend").is_none());
    assert!(cx.debug_bounds("button end").is_some());
}

#[gpui::test]
fn hardware_charts_read_out_where_the_pointer_is(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let data = Data {
        status: Status::Running,
        summary: Some(kounter::client::Summary {
            tick_ms: 1000,
            ..Default::default()
        }),
        mem: (0..60).map(|i| i as f32).collect(),
        ..Default::default()
    };
    view.update(cx, |v, cx| v.set_data(data, cx));
    choose(cx, "hardware menu", 1);
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Memory);
    assert!(cx.debug_bounds("chart readout").is_none());
    let chart = cx.debug_bounds("chart memory").unwrap();
    cx.simulate_mouse_move(chart.center(), None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("chart readout").is_some());
    let outside = chart.origin - gpui::point(gpui::px(0.), gpui::px(40.));
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("chart readout").is_none());
}

#[gpui::test]
fn compare_history_and_inspect_without_leaving_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let proc = process(33, 1, "editor", 11.);
    let mut data = Data {
        status: Status::Running,
        summary: Some(kounter::client::Summary {
            tick_ms: 1000,
            ..Default::default()
        }),
        processes: vec![proc.clone()],
        cpu: (0..60).map(|i| i as f32).collect(),
        ..Default::default()
    };
    data.set_detail(proc.pid, Some(detail(&proc)));
    view.update(cx, |v, cx| v.set_data(data, cx));
    cx.run_until_parked();
    let mid = cx.debug_bounds("plot CPU").unwrap().center();
    cx.simulate_mouse_move(mid, None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("history cursor").is_some());
    click(cx, "pause history");
    assert!(cx.debug_bounds("resume history").is_some());
    cx.simulate_keystrokes("space");
    assert!(cx.debug_bounds("pause history").is_some());
    cx.simulate_keystrokes("space escape");
    assert!(cx.debug_bounds("pause history").is_some());
    choose(cx, "ranking metric", 1);
    click(cx, "ranked 33");
    assert_eq!(cx.read(|cx| view.read(cx).selected_process(cx)), Some(33));
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
    assert!(cx.debug_bounds("inspector").is_some());
    cx.simulate_keystrokes("delete");
    assert_eq!(cx.read(|cx| view.read(cx).pane()), Pane::ConfirmEnd);
    cx.simulate_keystrokes("escape escape");
    assert!(cx.debug_bounds("inspector").is_none());
    click(cx, "all processes");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Processes);
    let mut big = process(24, 1, "large", 1.);
    big.memory = 40 << 20;
    view.update(cx, |v, cx| v.show(vec![proc, big], None, cx));
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| view.read(cx).process_rows(cx)), vec![24, 33]);
}

#[gpui::test]
fn search_and_keyboard_navigation_work_from_hardware_pages(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-3");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Cpu);
    click(cx, "find process");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Processes);
    assert!(cx.update(|w, cx| view.read(cx).filter_focused(w, cx)));
    cx.simulate_keystrokes("ctrl-1");
    assert_eq!(cx.read(|cx| view.read(cx).page()), Page::Overview);
}

#[gpui::test]
fn pinning_a_spike_replays_only_the_matching_sample(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    // At one tick every two seconds, either side of the exact midpoint rounds to
    // one of the two middle samples. Both belong to the previous leader.
    for seq in 1..=30 {
        let pid = if seq <= 16 { 44 } else { 77 };
        let data = Data {
            status: Status::Running,
            summary: Some(kounter::client::Summary {
                seq,
                tick_ms: 2000,
                ..Default::default()
            }),
            processes: vec![process(pid, 1, "worker", 50.)],
            cpu: vec![50.; seq as usize].into_iter().collect(),
            ..Default::default()
        };
        view.update(cx, |v, cx| v.set_data(data, cx));
    }
    cx.run_until_parked();
    assert!(cx.debug_bounds("ranked 77").is_some());
    cx.simulate_keystrokes("space");
    assert!(cx.debug_bounds("recorded 77").is_some());
    assert!(cx.debug_bounds("ranking metric").is_none());
    let mid = cx.debug_bounds("plot CPU").unwrap().center();
    cx.simulate_mouse_move(mid, None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("recorded 44").is_some());
    click(cx, "plot CPU");
    assert!(cx.debug_bounds("recorded 44").is_some());
    click(cx, "recorded 44");
    assert!(cx.debug_bounds("inspector").is_none());
    assert!(cx.debug_bounds("history cursor").is_some());
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("ranked 77").is_some());
    choose(cx, "time range", 2);
    click(cx, "plot CPU");
    let side = cx.debug_bounds("ranking panel").unwrap();
    let notice = cx.debug_bounds("missing ranking").unwrap();
    assert!(notice.left() >= side.left() + gpui::px(19.));
    assert!(notice.right() <= side.right() - gpui::px(19.));
    assert!(cx.debug_bounds("recorded 44").is_none());
    assert!(cx.debug_bounds("ranked 77").is_none());
    click(cx, "plot CPU");
    assert!(cx.debug_bounds("usage comparison").is_none());
    assert!(cx.debug_bounds("pause history").is_some());
    click(cx, "plot CPU");
    click(cx, "resume history");
    assert!(cx.debug_bounds("ranked 77").is_some());
}

#[gpui::test]
fn disks_wait_for_a_reply_before_reporting_no_filesystems(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-6");
    cx.run_until_parked();
    assert!(cx.debug_bounds("no filesystems").is_none());
    assert!(cx.debug_bounds("loading filesystems").is_some());

    view.update(cx, |v, cx| {
        v.set_data(
            Data {
                status: Status::Running,
                filesystems: Some(vec![]),
                ..Data::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("no filesystems").is_some());
    assert!(cx.debug_bounds("loading filesystems").is_none());
}

#[gpui::test]
fn disks_do_not_show_mount_usage_from_a_previous_visit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-6");
    view.update(cx, |v, cx| {
        v.set_data(
            Data {
                status: Status::Running,
                filesystems: Some(vec![kounter_proto::FilesystemInfo {
                    device: "sda1".into(),
                    fstype: "ext4".into(),
                    mounts: vec!["/mnt/archive".into()],
                    used: 1,
                    total: 2,
                    available: 1,
                }]),
                ..Data::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("filesystem 0").is_some());
    cx.simulate_keystrokes("ctrl-1 ctrl-6");
    cx.run_until_parked();
    assert!(cx.debug_bounds("filesystem 0").is_none());
    assert!(cx.debug_bounds("loading filesystems").is_some());
}

#[gpui::test]
fn sensors_filter_across_chips(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    choose(cx, "hardware menu", 5);
    let data = Data {
        sensors: ["temperature", "fan"]
            .map(|kind| kounter_proto::SensorInfo {
                id: kind.into(),
                chip: "test".into(),
                label: kind.into(),
                kind: kind.into(),
                value: 42.,
                high: 90.,
            })
            .to_vec(),
        ..Default::default()
    };
    view.update(cx, |v, cx| v.set_data(data, cx));
    cx.run_until_parked();
    click(cx, "chip Fans");
    assert!(cx.debug_bounds("sensor fan").is_some());
    assert!(cx.debug_bounds("sensor temperature").is_none());
    click(cx, "chip All");
    assert!(cx.debug_bounds("sensor temperature").is_some());
}

#[gpui::test]
fn sort_by_clicking_anywhere_on_the_heading(cx: &mut TestAppContext) {
    let mut large = process(30, 1, "beta", 2.);
    large.memory = 64 << 20;
    let (view, cx) = open_processes(cx, vec![large, process(10, 1, "alpha", 17.)]);
    let rows = |cx: &mut VisualTestContext| cx.read(|cx| view.read(cx).process_rows(cx));
    assert_eq!(rows(cx), vec![10, 30]);
    let head = cx.debug_bounds("sort Memory").unwrap();
    assert!(head.size.height >= gpui::px(35.) && head.size.width >= gpui::px(85.));
    // Leave the divider drag handles free on either side.
    for (at, order) in [
        (
            head.origin + gpui::point(gpui::px(9.), gpui::px(3.)),
            vec![30, 10],
        ),
        (
            head.bottom_right() - gpui::point(gpui::px(9.), gpui::px(3.)),
            vec![10, 30],
        ),
    ] {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(rows(cx), order);
    }
    click(cx, "sort Name");
    assert_eq!(rows(cx), vec![10, 30]);
    click(cx, "sort Name");
    assert_eq!(rows(cx), vec![30, 10]);
}

#[gpui::test]
fn minimum_window_fits_the_table_and_inspector(cx: &mut TestAppContext) {
    let (_, cx) = open_processes(cx, vec![process(10, 1, "editor", 5.)]);
    cx.simulate_resize(gpui::size(gpui::px(560.), gpui::px(500.)));
    cx.run_until_parked();
    let table = cx.debug_bounds("process list").unwrap();
    assert!(cx.debug_bounds("sort Disk").unwrap().right() <= table.right());
    assert!(cx.debug_bounds("sort Threads").is_none());
    click(cx, "process 10");
    assert_eq!(
        cx.debug_bounds("inspector").unwrap().size.width,
        table.size.width
    );
    click(cx, "close inspector");
    assert!(cx.debug_bounds("process 10").is_some());
    click(cx, "nav Overview");
    let toggle = cx.debug_bounds("toggle ranking").unwrap();
    assert!(toggle.top() >= cx.debug_bounds("plot Network").unwrap().bottom());
    assert!(toggle.bottom() <= gpui::px(500.));
    click(cx, "toggle ranking");
    assert_eq!(
        cx.debug_bounds("ranking panel").unwrap().size.width,
        table.size.width
    );
    click(cx, "toggle ranking");
    assert!(cx.debug_bounds("plot CPU").is_some());
}

#[gpui::test]
fn client_title_bar_has_square_controls_and_room_for_search(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let window = cx.update(|window, _| window.window_handle());
    cx.simulate_resize(gpui::size(gpui::px(560.), gpui::px(500.)));
    cx.simulate_window_decorations_change(
        window,
        gpui::Decorations::Client {
            tiling: Default::default(),
        },
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    // The title's content area and the three fixed-width GPUI controls share the same height.
    let title = cx.debug_bounds("title content").unwrap();
    let search = cx.debug_bounds("find process").unwrap();
    assert_eq!(title.size.height, gpui::px(34.));
    assert!(search.left() > title.right());
    assert!(search.right() <= gpui::px(560. - 34. * 3.), "{search:?}");
}

#[gpui::test]
fn view_and_filter_fit_at_minimum_width(cx: &mut TestAppContext) {
    let mut gpu = process(20, 1, "gpu", 3.);
    gpu.gpu = 50.;
    let (view, cx) = open_processes(cx, vec![process(10, 1, "editor", 5.), gpu]);
    cx.simulate_resize(gpui::size(gpui::px(560.), gpui::px(500.)));
    cx.run_until_parked();
    choose(cx, "filter menu", 0);
    assert_eq!(cx.read(|cx| view.read(cx).process_rows(cx)), vec![20]);
    choose(cx, "view menu", 2);
    choose(cx, "filter menu", 1);
    assert!(cx.debug_bounds("nav Settings").unwrap().right() <= gpui::px(560.));
    assert!(
        cx.debug_bounds("hardware menu").unwrap().right()
            <= cx.debug_bounds("view menu").unwrap().left()
    );
    choose(cx, "view menu", 0);
    choose(cx, "filter menu", 0);
    assert_eq!(cx.read(|cx| view.read(cx).process_rows(cx)), vec![10, 20]);
}

#[gpui::test]
fn floating_frame_leaves_room_for_all_columns(cx: &mut TestAppContext) {
    let (_, cx) = open_processes(cx, vec![process(3_604_900, 1, "editor", 5.)]);
    let handle = cx.update(|window, _| window.window_handle());
    cx.simulate_window_decorations_change(
        handle,
        gpui::Decorations::Client {
            tiling: Default::default(),
        },
    );
    for (width, last) in [(1080., "sort Threads"), (560., "sort Disk")] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(780.)));
        cx.run_until_parked();
        // The test window has no Root wrapper, so allow for the shadow explicitly.
        let right = cx.debug_bounds(last).unwrap().right();
        assert!(right <= gpui::px(width - 40.), "{width} {right:?}");
    }
}
