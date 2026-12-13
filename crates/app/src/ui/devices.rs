//! The Disks, Network and Sensors pages.

use super::Kounter;
use super::kit::{
    self, DASH, Line, Scale, card, card_head, card_title, label, legend, mono, page_head,
};
use crate::format;
use crate::theme::*;
use gpui::InteractiveElement;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px,
};
use gpui_component::{Icon, Sizable as _};
use gpui_kit_assets::IconName as Lucide;
use kounter_proto::{InterfaceInfo, SensorInfo};

/// How many recent readings a disk's, an interface's or a sensor's small graph shows.
const RECENT_SLOTS: usize = 120;

impl Kounter {
    pub(super) fn disks_page(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let write_color = second(ACCENT_DISK);
        let (read, write) = (s.and_then(|s| s.disk_read), s.and_then(|s| s.disk_write));
        let subtitle = match d.disks.len() {
            0 => String::new(),
            1 => "1 disk".to_owned(),
            n => format!("{n} disks"),
        };
        let disks: Vec<Div> = d
            .disks
            .iter()
            .map(|disk| {
                let recent = d.recent.pair(&disk.name);
                let title = if disk.model.is_empty() {
                    disk.name.clone()
                } else {
                    disk.model.clone()
                };
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(card_head(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .min_w_0()
                            .child(
                                Icon::new(Lucide::HardDrive)
                                    .with_size(px(16.))
                                    .text_color(hsla(ACCENT_DISK)),
                            )
                            .child(card_title(
                                title,
                                format!("{} · {}", disk.name, format::bytes(disk.size)),
                            )),
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(14.))
                            .child(legend(ACCENT_DISK, "Read", format::rate(disk.read)))
                            .child(legend(write_color, "Write", format::rate(disk.write))),
                    ))
                    .child(kit::duo(
                        (
                            ACCENT_DISK,
                            recent.map(|r| r.0.last(RECENT_SLOTS)).unwrap_or_default(),
                        ),
                        (
                            write_color,
                            recent.map(|r| r.1.last(RECENT_SLOTS)).unwrap_or_default(),
                        ),
                        RECENT_SLOTS,
                        100_000.0,
                        48.,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(label("Busy").w(px(40.)).flex_none())
                            .child(kit::meter((disk.busy / 100.0) as f32, ACCENT_DISK, 6.))
                            .child(
                                div()
                                    .w(px(40.))
                                    .flex_none()
                                    .text_right()
                                    .text_size(px(13.))
                                    .child(format!("{:.0}%", disk.busy)),
                            ),
                    )
            })
            .collect();
        kit::page()
            .child(page_head(
                "Disks",
                subtitle,
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(card_head(
                        card_title("Disk throughput", "All drives"),
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(legend(
                                ACCENT_DISK,
                                "Read",
                                read.map_or(DASH.to_owned(), format::rate),
                            ))
                            .child(legend(
                                write_color,
                                "Write",
                                write.map_or(DASH.to_owned(), format::rate),
                            )),
                    ))
                    .child(kit::chart(
                        "disks",
                        vec![
                            Line::main(ACCENT_DISK, d.disk_read.last(slots)),
                            Line::second(write_color, d.disk_write.last(slots)),
                        ],
                        slots,
                        self.range.seconds(),
                        Scale::Rate(1_000_000.0),
                        180.,
                        window,
                        cx,
                    )),
            )
            .children(disks)
            .child(self.filesystems_card())
    }

    fn filesystems_card(&self) -> impl IntoElement {
        let list = self.data.filesystems.as_deref().unwrap_or_default();
        let rows = list.iter().enumerate().map(|(i, fs)| {
            let used = fs.fullness() as f32;
            let color = if used >= 0.95 {
                HOT
            } else if used >= 0.85 {
                WARM
            } else {
                ACCENT_DISK
            };
            let (first, rest) = match fs.mounts.split_first() {
                Some((first, rest)) => (first.clone(), rest.join("  ")),
                None => (fs.device.clone(), String::new()),
            };
            div()
                .debug_selector(move || format!("filesystem {i}"))
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(16.))
                .py(px(10.))
                .when(i > 0, |r| r.border_t_1().border_color(hsla(LINE_SOFT)))
                .child(
                    div()
                        .w(px(185.))
                        .flex_none()
                        .min_w_0()
                        .font_features(kit::words())
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .items_baseline()
                                .min_w_0()
                                .child(
                                    mono()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(first),
                                )
                                .child(label(rest).truncate()),
                        )
                        .child(label(format!("{} · {}", fs.device, fs.fstype))),
                )
                .child(kit::meter(used, color, 6.))
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .text_right()
                        .text_size(px(13.))
                        .child(format!(
                            "{} of {}",
                            format::bytes(fs.used),
                            format::bytes(fs.total)
                        )),
                )
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .text_right()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("{:.0}%", used * 100.0)),
                )
        });
        card()
            .flex()
            .flex_col()
            .child(div().px(px(16.)).pt(px(14.)).pb(px(6.)).child(card_title(
                "Filesystems",
                "Space used on each mounted filesystem",
            )))
            .children(rows)
            .when(list.is_empty(), |c| {
                let (message, selector) = if self.data.filesystems.is_some() {
                    ("No filesystems found.", "no filesystems")
                } else {
                    ("Loading filesystems…", "loading filesystems")
                };
                c.child(kit::empty(message).debug_selector(move || selector.into()))
            })
            .child(div().h(px(6.)))
    }

    pub(super) fn network_page(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let up_color = second(ACCENT_NETWORK);
        let subtitle = s
            .and_then(|s| s.net_peak)
            .map(|(down, up)| {
                format!(
                    "Peak download {}  ·  Peak upload {}",
                    format::rate(down),
                    format::rate(up)
                )
            })
            .unwrap_or_default();
        // A card for each connected physical interface; a row for each of the others.
        let (physical, others): (Vec<&InterfaceInfo>, Vec<&InterfaceInfo>) = d
            .interfaces
            .iter()
            .partition(|i| i.kind != "virtual" && i.state != "down");
        let cards: Vec<(usize, Div)> = physical
            .iter()
            .map(|i| (3, self.interface_card(i, up_color)))
            .collect();
        kit::page()
            .child(page_head(
                "Network",
                subtitle,
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(card_head(
                        card_title("Network traffic", "Physical interfaces"),
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(legend(
                                ACCENT_NETWORK,
                                "Down",
                                s.and_then(|s| s.net_down)
                                    .map_or(DASH.to_owned(), format::rate),
                            ))
                            .child(legend(
                                up_color,
                                "Up",
                                s.and_then(|s| s.net_up)
                                    .map_or(DASH.to_owned(), format::rate),
                            )),
                    ))
                    .child(kit::chart(
                        "network",
                        vec![
                            Line::main(ACCENT_NETWORK, d.net_down.last(slots)),
                            Line::second(up_color, d.net_up.last(slots)),
                        ],
                        slots,
                        self.range.seconds(),
                        Scale::Rate(100_000.0),
                        200.,
                        window,
                        cx,
                    )),
            )
            .when(!cards.is_empty(), |p| {
                p.child(kit::two_columns(cards, window))
            })
            .when(!others.is_empty(), |p| {
                p.child(other_interfaces(&others, window))
            })
    }

    fn interface_card(&self, i: &InterfaceInfo, up_color: u32) -> Div {
        let recent = self.data.recent.pair(&i.name);
        let icon = if i.kind == "wireless" {
            Lucide::Wifi
        } else {
            Lucide::EthernetPort
        };
        let kind = if i.kind == "wireless" {
            "Wi-Fi"
        } else {
            "Wired"
        };
        let stat = |name: &'static str, value: String| {
            div()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label(name))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
        };
        card()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(card_head(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w_0()
                    .child(
                        Icon::new(icon)
                            .with_size(px(16.))
                            .text_color(hsla(ACCENT_NETWORK)),
                    )
                    .child(card_title(i.name.clone(), kind)),
                state_pill(&i.state),
            ))
            .child(kit::duo(
                (
                    ACCENT_NETWORK,
                    recent.map(|r| r.0.last(RECENT_SLOTS)).unwrap_or_default(),
                ),
                (
                    up_color,
                    recent.map(|r| r.1.last(RECENT_SLOTS)).unwrap_or_default(),
                ),
                RECENT_SLOTS,
                10_000.0,
                48.,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(stat("Down", format::rate(i.down)))
                    .child(stat("Up", format::rate(i.up)))
                    .child(stat("Received", format::bytes(i.rx_total)))
                    .child(stat("Sent", format::bytes(i.tx_total))),
            )
            .when(!i.addresses.is_empty(), |c| {
                c.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(i.addresses.iter().map(|a| {
                            mono()
                                .text_size(px(11.))
                                .text_color(hsla(TEXT_2))
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(hsla(BG))
                                .border_1()
                                .border_color(hsla(INSET_LINE))
                                .child(a.clone())
                        })),
                )
            })
    }

    pub(super) fn sensors_page(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let d = &self.data;
        let mut chips: Vec<(String, Vec<&SensorInfo>)> = Vec::new();
        let filters = div().flex().items_center().gap(px(6.)).children(
            [
                (None, "All"),
                (Some("temperature"), "Temperature"),
                (Some("fan"), "Fans"),
                (Some("power"), "Power"),
                (Some("voltage"), "Voltage"),
                (Some("current"), "Current"),
            ]
            .into_iter()
            .filter(|(kind, _)| {
                kind.is_none_or(|k| {
                    self.sensor_kind == Some(k) || d.sensors.iter().any(|s| s.kind == k)
                })
            })
            .map(|(kind, name)| {
                super::processes::chip_frame(name, name, self.sensor_kind == kind)
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sensor_kind = kind;
                        cx.notify();
                    }))
            }),
        );
        for sensor in d
            .sensors
            .iter()
            .filter(|s| self.sensor_kind.is_none_or(|k| s.kind == k))
        {
            match chips.last_mut() {
                Some((chip, list)) if *chip == sensor.chip => list.push(sensor),
                _ => chips.push((sensor.chip.clone(), vec![sensor])),
            }
        }
        let count: usize = chips.iter().map(|(_, list)| list.len()).sum();
        let subtitle = match (count, chips.len()) {
            (0, _) => String::new(),
            (1, 1) => "1 reading".to_owned(),
            (n, 1) => format!("{n} readings from one chip"),
            (n, c) => format!("{n} readings from {c} chips"),
        };
        let cards: Vec<(usize, Div)> = chips
            .into_iter()
            .map(|(chip, list)| (list.len() + 2, self.chip_card(chip, &list)))
            .collect();
        kit::page()
            .child(page_head("Sensors", subtitle, None))
            .child(filters.flex_wrap())
            .map(|p| {
                if cards.is_empty() {
                    p.child(card().child(kit::empty(if self.sensor_kind.is_some() {
                        "No readings"
                    } else if d.summary.is_some() {
                        "No sensors reported."
                    } else {
                        "Waiting for the collector…"
                    })))
                } else {
                    p.child(kit::two_columns(cards, window))
                }
            })
    }

    fn chip_card(&self, chip: String, list: &[&SensorInfo]) -> Div {
        let alone = list.len() == 1;
        let rows = list.iter().enumerate().map(|(i, sensor)| {
            let (value, color) = reading(sensor);
            let recent = self
                .data
                .recent
                .single(&sensor.id)
                .map(|r| r.last(RECENT_SLOTS))
                .unwrap_or_default();
            // The least change worth drawing as a swing.
            let span = match sensor.kind.as_str() {
                "temperature" => 10.0,
                "fan" => 400.0,
                "power" => 20.0,
                "voltage" => 0.1,
                _ => 1.0,
            };
            div()
                .debug_selector({
                    let id = sensor.id.clone();
                    move || format!("sensor {id}")
                })
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(16.))
                .h(px(40.))
                .when(i > 0, |r| r.border_t_1().border_color(hsla(LINE_SOFT)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .w(px(150.))
                        .flex_none()
                        .min_w_0()
                        .child(
                            Icon::new(kind_icon(&sensor.kind))
                                .with_size(px(13.))
                                .text_color(hsla(MUTED)),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_features(kit::words())
                                .truncate()
                                .child(sensor_label(sensor, alone)),
                        ),
                )
                .child(div().flex_1().min_w_0().child(kit::trend(
                    color,
                    recent,
                    RECENT_SLOTS,
                    span,
                    24.,
                )))
                .child(
                    div()
                        .w(px(86.))
                        .flex_none()
                        .text_right()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hsla(if color == SENSOR_OK { TEXT } else { color }))
                        .child(value),
                )
        });
        card()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(6.))
                    .child(card_title(chip, "")),
            )
            .children(rows)
            .child(div().h(px(6.)))
    }
}

/// A sensor's label, except that a chip's only input, still called by its file's name
/// (`temp1`), is called by what it measures.
fn sensor_label(sensor: &SensorInfo, alone: bool) -> String {
    let raw = sensor.label.trim_end_matches(|c: char| c.is_ascii_digit());
    let stem = matches!(raw, "temp" | "fan" | "power" | "in" | "curr");
    if !(alone && stem && raw.len() < sensor.label.len()) {
        return sensor.label.clone();
    }
    match sensor.kind.as_str() {
        "temperature" => "Temperature",
        "fan" => "Fan",
        "power" => "Power",
        "voltage" => "Voltage",
        "current" => "Current",
        _ => return sensor.label.clone(),
    }
    .to_owned()
}

/// The color of a sensor's graph when nothing is near its limit.
const SENSOR_OK: u32 = 0x8FA3B8;

/// A sensor's value with its unit, and the color that says how close it is to its limit.
fn reading(s: &SensorInfo) -> (String, u32) {
    let v = s.value;
    let text = match s.kind.as_str() {
        "temperature" => format!("{v:.0} °C"),
        "fan" => format!("{v:.0} RPM"),
        "power" => format!("{v:.1} W"),
        "voltage" => format!("{v:.2} V"),
        "current" => format!("{v:.2} A"),
        _ => format!("{v:.1}"),
    };
    let color = if s.kind == "temperature" {
        // Without a limit from the chip, judge against 100 °C.
        let high = if s.high > 0.0 { s.high } else { 100.0 };
        if v >= high * 0.95 {
            HOT
        } else if v >= high * 0.8 {
            WARM
        } else {
            SENSOR_OK
        }
    } else {
        SENSOR_OK
    };
    (text, color)
}

fn kind_icon(kind: &str) -> Lucide {
    match kind {
        "temperature" => Lucide::Thermometer,
        "fan" => Lucide::Fan,
        "power" => Lucide::Zap,
        _ => Lucide::Activity,
    }
}

/// The kernel's operstate as a small colored label.
fn state_pill(state: &str) -> Div {
    let (text, color) = match state {
        "up" => ("Connected", OK),
        "down" | "lowerlayerdown" | "notpresent" => ("Disconnected", MUTED),
        "dormant" => ("Waiting", WARM),
        _ => ("Unknown", MUTED),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(3.))
        .rounded(px(10.))
        .border_1()
        .border_color(hsla(LINE))
        .text_size(px(11.))
        .text_color(hsla(TEXT_2))
        .child(div().size(px(6.)).rounded_full().bg(hsla(color)))
        .child(text)
}

/// Disconnected and virtual interfaces, one row each.
fn other_interfaces(list: &[&InterfaceInfo], window: &gpui::Window) -> impl IntoElement {
    let narrow = window.viewport_size().width < px(820.);
    let header = ["Interface", "Kind", "Down", "Up", "Received", "Sent"];
    let cell = |i: usize| {
        let d = div().px(px(12.)).min_w_0();
        match i {
            0 => d
                .flex_1()
                .flex_basis(px(0.))
                .pl(px(16.))
                .font_features(kit::words()),
            1 => d.w(px(if narrow { 156. } else { 170. })).flex_none(),
            _ => d.w(px(110.)).flex_none().text_right(),
        }
    };
    let row = |cells: [String; 6], head: bool| {
        div()
            .flex()
            .items_center()
            .h(px(if head { 32. } else { 36. }))
            .border_t_1()
            .border_color(hsla(LINE_SOFT))
            .text_size(px(if head { 12. } else { 13. }))
            .when(head, |r| {
                r.text_color(hsla(MUTED)).font_weight(FontWeight::MEDIUM)
            })
            .children(
                cells
                    .into_iter()
                    .enumerate()
                    .filter(|(n, _)| !narrow || *n < 4)
                    .map(|(n, text)| cell(n).truncate().child(text)),
            )
    };
    card()
        .flex()
        .flex_col()
        .child(div().px(px(16.)).pt(px(14.)).pb(px(10.)).child(card_title(
            "Other interfaces",
            "Disconnected and virtual interfaces",
        )))
        .child(row(header.map(str::to_owned), true))
        .children(list.iter().map(|i| {
            row(
                [
                    i.name.clone(),
                    match (i.kind.as_str(), i.state.as_str()) {
                        ("wired", _) => "Wired, disconnected".to_owned(),
                        ("wireless", _) => "Wi-Fi, disconnected".to_owned(),
                        (_, "down") => "Virtual, down".to_owned(),
                        _ => "Virtual".to_owned(),
                    },
                    format::rate(i.down),
                    format::rate(i.up),
                    format::bytes(i.rx_total),
                    format::bytes(i.tx_total),
                ],
                false,
            )
        }))
        .child(div().h(px(4.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensor_labels() {
        let sensor = |label: &str, kind: &str| SensorInfo {
            chip: String::new(),
            label: label.to_owned(),
            kind: kind.to_owned(),
            id: String::new(),
            value: 0.0,
            high: -1.0,
        };
        assert_eq!(
            sensor_label(&sensor("temp1", "temperature"), true),
            "Temperature"
        );
        assert_eq!(
            sensor_label(&sensor("temp1", "temperature"), false),
            "temp1"
        );
        assert_eq!(sensor_label(&sensor("in0", "voltage"), true), "Voltage");
        assert_eq!(sensor_label(&sensor("Tctl", "temperature"), true), "Tctl");
        assert_eq!(sensor_label(&sensor("temp", "temperature"), true), "temp");
    }
}
