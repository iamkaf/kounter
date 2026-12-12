//! The Settings page: the collector's update rate and the accent color.

use super::Kounter;
use super::kit::{self, card, card_title, label, mono};
use super::processes::chip_frame;
use crate::settings::{self, Accent};
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{Context, IntoElement, ParentElement, StatefulInteractiveElement as _, Styled, div, px};

/// The update rates offered, in milliseconds, with their labels.
const TICKS: [(u32, &str); 5] = [
    (250, "250 ms"),
    (500, "500 ms"),
    (1000, "1 s"),
    (2000, "2 s"),
    (5000, "5 s"),
];

impl Kounter {
    pub(super) fn settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        kit::page()
            .max_w(px(820.))
            .mx_auto()
            .child(kit::page_head(
                "Settings",
                "Changes are saved automatically",
                None,
            ))
            .child(self.rate_card(cx))
            .child(self.accent_card(cx))
            .child(shortcuts())
            .child(about_card())
    }

    fn rate_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = self.data.summary.as_ref();
        let current = self.pending_tick.or(summary.map(|s| s.tick_ms));
        let chips = TICKS.map(|(ms, text)| {
            chip_frame(text, text, current == Some(ms))
                .child(text)
                .when(self.proxy.is_some(), |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| this.set_tick(ms, cx)))
                })
        });
        let note = match summary {
            Some(s) => format!(
                "Collector CPU usage is {:.1}%. Faster updates use more CPU. History covers \
                 one hour.",
                s.collector_cpu
            ),
            None => "The collector isn't running, so the rate can't be changed.".to_owned(),
        };
        section("Update rate", "Applies to the app, panel widgets and tray.")
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            .child(label(note))
    }

    fn accent_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let choice = |accent: Accent, text: &'static str, color: Option<u32>| {
            chip_frame(text, text, self.settings.accent == accent)
                .gap(px(8.))
                .child(
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(hsla(color.unwrap_or(ACCENT_CPU)))
                        .when(color.is_none(), |d| d.opacity(0.35)),
                )
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_accent(accent, cx)))
        };
        let note = match (self.settings.accent, self.system_accent) {
            (_, Some(hex)) => {
                format!("Plasma currently uses #{hex:06X}.")
            }
            (Accent::System, None) => {
                "No accent found in ~/.config/kdeglobals; using Kounter blue.".to_owned()
            }
            (Accent::Kounter, None) => "No accent found in ~/.config/kdeglobals.".to_owned(),
        };
        section(
            "Accent",
            "Used for selections, CPU graphs and keyboard focus.",
        )
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(choice(Accent::Kounter, "Kounter blue", Some(ACCENT_CPU)))
                .child(choice(Accent::System, "Plasma accent", self.system_accent)),
        )
        .child(label(note))
    }

    /// Ask the collector to sample every `ms`; the chip shows it until the summaries do.
    fn set_tick(&mut self, ms: u32, cx: &mut Context<Self>) {
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        self.pending_tick = Some(ms);
        cx.notify();
        self._set_tick = Some(cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { proxy.set_tick(ms).await })
                .await;
            let _ = this.update(cx, |t, _| match reply {
                // The collector may have clamped it; its summaries will say.
                Ok(set) if set == ms => {}
                Ok(_) => t.pending_tick = None,
                Err(e) => {
                    eprintln!("kounter: could not set the update rate: {e}");
                    t.pending_tick = None;
                }
            });
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    fn choose_accent(&mut self, accent: Accent, cx: &mut Context<Self>) {
        if self.settings.accent == accent {
            return;
        }
        self.settings.accent = accent;
        if self.persist
            && let Err(e) = self.settings.save()
        {
            eprintln!("kounter: could not save the settings: {e}");
        }
        self.apply_accent(cx);
        cx.notify();
    }

    /// Use the accent the settings ask for.
    pub(super) fn apply_accent(&mut self, cx: &mut Context<Self>) {
        let hex = match self.settings.accent {
            Accent::Kounter => ACCENT_CPU,
            Accent::System => self.system_accent.unwrap_or(ACCENT_CPU),
        };
        if set_accent(hex, cx) {
            cx.refresh_windows();
        }
    }

    /// Re-read Plasma's accent if kdeglobals changed. Returns true if the accent did.
    pub(super) fn check_system_accent(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = settings::kdeglobals_changed();
        if changed.is_some() && changed == self.kdeglobals_seen {
            return false;
        }
        self.kdeglobals_seen = changed;
        let accent = settings::system_accent();
        if accent == self.system_accent {
            return false;
        }
        self.system_accent = accent;
        if self.page == super::Page::Settings {
            cx.notify();
        }
        true
    }
}

fn section(title: &'static str, subtitle: &'static str) -> gpui::Div {
    card()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(16.))
        .child(card_title(title, subtitle))
}

fn shortcuts() -> gpui::Div {
    section("Keyboard shortcuts", "").children(
        [
            (
                "Ctrl + 1–8",
                "Switch tabs in order, from Overview to Sensors",
            ),
            ("/  or  Ctrl + F", "Find a process"),
            ("Space", "Pause or resume the activity graphs"),
            ("Delete", "Ask to end the selected process"),
            ("Escape", "Cancel, close details or return to live graphs"),
        ]
        .map(|(key, action)| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(13.))
                .child(mono().w(px(140.)).text_color(hsla(link())).child(key))
                .child(action)
        }),
    )
}

fn about_card() -> impl IntoElement {
    let row = |name: &'static str, value: gpui::Div| {
        div()
            .flex()
            .gap(px(12.))
            .text_size(px(13.))
            .child(div().w(px(120.)).text_color(hsla(MUTED)).child(name))
            .child(value.text_color(hsla(TEXT_2)))
    };
    section("About", "Kounter, a system monitor for KDE Plasma.")
        .child(row("Version", mono().child(env!("CARGO_PKG_VERSION"))))
        .child(row("Configuration", mono().child("~/.config/kounter/")))
        .child(row(
            "Panel widget",
            div()
                .font_features(kit::words())
                .child("Right-click it and choose Configure."),
        ))
}
