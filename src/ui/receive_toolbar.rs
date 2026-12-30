use std::rc::Rc;

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{Locale, tr_shared};
use crate::model::{ReceiveViewState, SendLineEnding};
use crate::ui::filter_bar::LogFilterBar;
use crate::ui::motion::{
    TOGGLE_TRANSITION_MS, TransitionFlag, animate_toggle_colors, lerp_color, transparent_like,
};
use crate::ui::theme::NanoTheme;
use crate::ui::theme_store::{contrast_foreground, send_card_shadow};

pub type ToolbarActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Recessed receive/send toolbar with an optional filter drawer that expands
/// upward inside the same surface, above the tool buttons.
#[derive(IntoElement)]
pub struct ReceiveToolbar {
    theme: NanoTheme,
    locale: Locale,
    state: ReceiveViewState,
    send_hex: bool,
    line_ending: SendLineEnding,
    search_open: bool,
    rx_hex_flag: TransitionFlag,
    rx_timestamp_flag: TransitionFlag,
    rx_pause_flag: TransitionFlag,
    rx_auto_scroll_flag: TransitionFlag,
    tx_send_hex_flag: TransitionFlag,
    tx_line_ending_flag: TransitionFlag,
    on_toggle_hex: ToolbarActionCallback,
    on_toggle_timestamp: ToolbarActionCallback,
    on_toggle_pause: ToolbarActionCallback,
    on_toggle_auto_scroll: ToolbarActionCallback,
    on_clear: ToolbarActionCallback,
    on_save: ToolbarActionCallback,
    on_toggle_search: ToolbarActionCallback,
    on_toggle_send_hex: ToolbarActionCallback,
    on_cycle_line_ending: ToolbarActionCallback,
    stream: Option<(bool, SharedString, ToolbarActionCallback)>,
    filter: Option<(bool, bool, ToolbarActionCallback)>,
    filter_panel: Option<LogFilterBar>,
    /// `(collapsed, callback)`: fold/unfold toggle for the send card, shown at the right end.
    send_collapse: Option<(bool, ToolbarActionCallback)>,
    /// Key combination appended to the pause tooltip, e.g. `Ctrl+Space`.
    pause_shortcut: Option<SharedString>,
    /// Key combination appended to the search tooltip, e.g. `Ctrl+F`.
    search_shortcut: Option<SharedString>,
    /// `(copied, callback)`: "copy all" button; `copied` shows the confirmation tick.
    copy_all: Option<(bool, ToolbarActionCallback)>,
}

impl ReceiveToolbar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        theme: NanoTheme,
        locale: Locale,
        state: ReceiveViewState,
        send_hex: bool,
        line_ending: SendLineEnding,
        search_open: bool,
        rx_hex_flag: TransitionFlag,
        rx_timestamp_flag: TransitionFlag,
        rx_pause_flag: TransitionFlag,
        rx_auto_scroll_flag: TransitionFlag,
        tx_send_hex_flag: TransitionFlag,
        tx_line_ending_flag: TransitionFlag,
        on_toggle_hex: ToolbarActionCallback,
        on_toggle_timestamp: ToolbarActionCallback,
        on_toggle_pause: ToolbarActionCallback,
        on_toggle_auto_scroll: ToolbarActionCallback,
        on_clear: ToolbarActionCallback,
        on_save: ToolbarActionCallback,
        on_toggle_search: ToolbarActionCallback,
        on_toggle_send_hex: ToolbarActionCallback,
        on_cycle_line_ending: ToolbarActionCallback,
    ) -> Self {
        Self {
            theme,
            locale,
            state,
            send_hex,
            line_ending,
            search_open,
            rx_hex_flag,
            rx_timestamp_flag,
            rx_pause_flag,
            rx_auto_scroll_flag,
            tx_send_hex_flag,
            tx_line_ending_flag,
            on_toggle_hex,
            on_toggle_timestamp,
            on_toggle_pause,
            on_toggle_auto_scroll,
            on_clear,
            on_save,
            on_toggle_search,
            on_toggle_send_hex,
            on_cycle_line_ending,
            stream: None,
            filter: None,
            filter_panel: None,
            send_collapse: None,
            pause_shortcut: None,
            search_shortcut: None,
            copy_all: None,
        }
    }

    /// Adds the "copy all logs" button beside Save.
    pub fn copy_all(mut self, copied: bool, callback: ToolbarActionCallback) -> Self {
        self.copy_all = Some((copied, callback));
        self
    }

    pub fn send_collapse(mut self, collapsed: bool, callback: ToolbarActionCallback) -> Self {
        self.send_collapse = Some((collapsed, callback));
        self
    }

    pub fn pause_shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.pause_shortcut = Some(keys.into());
        self
    }

    pub fn search_shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.search_shortcut = Some(keys.into());
        self
    }

    pub fn stream_output(
        mut self,
        active: bool,
        tooltip: SharedString,
        callback: ToolbarActionCallback,
    ) -> Self {
        self.stream = Some((active, tooltip, callback));
        self
    }

    pub fn log_filter(mut self, open: bool, active: bool, callback: ToolbarActionCallback) -> Self {
        self.filter = Some((open, active, callback));
        self
    }

    pub fn filter_panel(mut self, panel: Option<LogFilterBar>) -> Self {
        self.filter_panel = panel;
        self
    }

    fn tool_button(
        &self,
        id: &'static str,
        tooltip: SharedString,
        toggle_flag: Option<TransitionFlag>,
        on_click: ToolbarActionCallback,
        content: AnyElement,
    ) -> AnyElement {
        let base = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.))
            .min_w(px(22.))
            .px_1()
            .rounded(px(6.))
            .hover(|s| {
                s.bg(self.theme.bg_hover)
                    .text_color(self.theme.text_primary)
            })
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            })
            .child(content);

        match toggle_flag {
            Some(flag) => {
                let (fg_from, fg_to) =
                    flag.color_pair(self.theme.text_secondary, self.theme.accent_blue_hover);
                animate_toggle_colors(base, id, flag, TOGGLE_TRANSITION_MS, move |el, delta| {
                    el.text_color(lerp_color(fg_from, fg_to, delta))
                })
            }
            None => base
                .text_color(self.theme.text_secondary)
                .into_any_element(),
        }
    }

    fn text_tool_button(
        &self,
        id: &'static str,
        label: &'static str,
        tooltip: SharedString,
        toggle_flag: Option<TransitionFlag>,
        on_click: ToolbarActionCallback,
    ) -> AnyElement {
        self.tool_button(id, tooltip, toggle_flag, on_click, label.into_any_element())
    }

    fn pause_tool_button(&self) -> AnyElement {
        let paused = self.state.paused;
        let flag = TransitionFlag {
            active: paused,
            epoch: self.rx_pause_flag.epoch,
        };
        let base_tip = tr_shared(
            self.locale,
            if paused {
                "tooltip.rx_resume"
            } else {
                "tooltip.rx_pause"
            },
        );
        let tooltip: SharedString = match &self.pause_shortcut {
            Some(keys) => format!("{base_tip} ({keys})").into(),
            None => base_tip,
        };
        let (bg_from, bg_to) = flag.color_pair(
            transparent_like(self.theme.accent_blue),
            self.theme.accent_blue,
        );
        let (fg_from, fg_to) = flag.color_pair(
            self.theme.text_secondary,
            contrast_foreground(self.theme.accent_blue),
        );
        let hover_bg = if paused {
            self.theme.accent_blue_hover
        } else {
            self.theme.bg_hover
        };
        let hover_fg = if paused {
            contrast_foreground(self.theme.accent_blue_hover)
        } else {
            self.theme.text_primary
        };
        let on_click = self.on_toggle_pause.clone();
        let base = div()
            .id("rx-tool-pause")
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.))
            .min_w(px(22.))
            .when(paused, |this| this.px_2().gap_1())
            .when(!paused, |this| this.px_1())
            .rounded(px(6.))
            .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            })
            .child(
                Icon::new(if paused {
                    LucideIcon::Play
                } else {
                    LucideIcon::Pause
                })
                .size(px(if paused { 12. } else { 14. })),
            )
            .when(paused, |this| {
                this.child(tr_shared(self.locale, "tooltip.rx_paused_label"))
            });

        animate_toggle_colors(
            base,
            "rx-tool-pause",
            flag,
            TOGGLE_TRANSITION_MS,
            move |el, delta| {
                el.bg(lerp_color(bg_from, bg_to, delta))
                    .text_color(lerp_color(fg_from, fg_to, delta))
            },
        )
    }

    fn icon_tool_button(
        &self,
        id: &'static str,
        icon: LucideIcon,
        tooltip: SharedString,
        toggle_flag: Option<TransitionFlag>,
        on_click: ToolbarActionCallback,
    ) -> AnyElement {
        self.tool_button(
            id,
            tooltip,
            toggle_flag,
            on_click,
            Icon::new(icon).size(px(14.)).into_any_element(),
        )
    }
}

impl RenderOnce for ReceiveToolbar {
    fn render(self, _window: &mut Window, _: &mut App) -> impl IntoElement {
        // Recessed "drawer" strip tucked underneath the send card: inset from the
        // card edges, darker surface, rounded top. The lower part is covered by
        // the send card (which overlaps it via a negative top margin).
        // Collapsed send card: the toolbar sits on top of the (short) strip instead,
        // so it only needs a normal bottom padding and a fully rounded drawer.
        let collapsed = self.send_collapse.as_ref().is_some_and(|(c, _)| *c);
        let strip = h_flex()
            .id("receive-toolbar")
            .w_full()
            .justify_start()
            .items_center()
            .px_2()
            .pt(px(4.))
            .pb(px(if collapsed { 4. } else { 16. }))
            .gap_1();
        let locale = self.locale;
        let filter_active = self.filter.as_ref().is_some_and(|(_, active, _)| *active);
        let tools = strip
            .child(self.text_tool_button(
                "rx-tool-hex",
                "H↓",
                tr_shared(locale, "tooltip.rx_hex"),
                Some(TransitionFlag {
                    active: self.state.hex_mode,
                    epoch: self.rx_hex_flag.epoch,
                }),
                self.on_toggle_hex.clone(),
            ))
            .child(self.icon_tool_button(
                "rx-tool-timestamp",
                LucideIcon::Clock,
                tr_shared(locale, "tooltip.rx_timestamp"),
                Some(TransitionFlag {
                    active: self.state.show_timestamp,
                    epoch: self.rx_timestamp_flag.epoch,
                }),
                self.on_toggle_timestamp.clone(),
            ))
            .child(div().w(px(1.)).h(px(14.)).mx_1().bg(self.theme.border_card))
            .child(self.pause_tool_button())
            .child(self.icon_tool_button(
                "rx-tool-auto-scroll",
                LucideIcon::ArrowDownToLine,
                tr_shared(locale, "tooltip.rx_autoscroll"),
                Some(TransitionFlag {
                    active: self.state.auto_scroll,
                    epoch: self.rx_auto_scroll_flag.epoch,
                }),
                self.on_toggle_auto_scroll.clone(),
            ))
            .child(self.icon_tool_button(
                "rx-tool-clear",
                LucideIcon::Trash,
                tr_shared(
                    locale,
                    if filter_active {
                        "filter.clear_tooltip"
                    } else {
                        "tooltip.rx_clear"
                    },
                ),
                None,
                self.on_clear.clone(),
            ))
            .child(self.icon_tool_button(
                "rx-tool-save",
                LucideIcon::Download,
                tr_shared(locale, "tooltip.rx_save"),
                None,
                self.on_save.clone(),
            ))
            .children(self.copy_all.as_ref().map(|(copied, callback)| {
                self.icon_tool_button(
                    "rx-tool-copy-all",
                    if *copied {
                        LucideIcon::Check
                    } else {
                        LucideIcon::Copy
                    },
                    tr_shared(
                        locale,
                        if *copied {
                            "tooltip.rx_copied"
                        } else {
                            "tooltip.rx_copy_all"
                        },
                    ),
                    None,
                    callback.clone(),
                )
            }))
            .child(self.icon_tool_button(
                "rx-tool-search",
                LucideIcon::Search,
                match &self.search_shortcut {
                    Some(keys) => {
                        format!("{} ({keys})", tr_shared(locale, "tooltip.rx_search")).into()
                    }
                    None => tr_shared(locale, "tooltip.rx_search"),
                },
                if self.search_open {
                    Some(TransitionFlag {
                        active: true,
                        epoch: 0,
                    })
                } else {
                    None
                },
                self.on_toggle_search.clone(),
            ))
            .children(self.filter.as_ref().map(|(open, active, callback)| {
                self.tool_button(
                    "rx-tool-filter",
                    tr_shared(locale, "filter.toggle_tooltip"),
                    (*open || *active).then_some(TransitionFlag {
                        active: true,
                        epoch: 0,
                    }),
                    callback.clone(),
                    h_flex()
                        .gap_0p5()
                        .child(Icon::new(LucideIcon::ListFilter).size(px(14.)))
                        .children(active.then(|| {
                            div()
                                .size(px(4.))
                                .rounded_full()
                                .bg(self.theme.accent_blue_hover)
                        }))
                        .into_any_element(),
                )
            }))
            .children(self.stream.as_ref().map(|(active, tooltip, callback)| {
                self.icon_tool_button(
                    "rx-tool-stream",
                    LucideIcon::FileInput,
                    tooltip.clone(),
                    active.then_some(TransitionFlag {
                        active: true,
                        epoch: 0,
                    }),
                    callback.clone(),
                )
            }))
            .child(div().w(px(1.)).h(px(14.)).mx_1().bg(self.theme.border_card))
            .child(self.text_tool_button(
                "tx-tool-send-hex",
                "H↑",
                tr_shared(locale, "tooltip.tx_hex_send"),
                Some(TransitionFlag {
                    active: self.send_hex,
                    epoch: self.tx_send_hex_flag.epoch,
                }),
                self.on_toggle_send_hex.clone(),
            ))
            .child(self.text_tool_button(
                "tx-tool-line-ending",
                self.line_ending.label(),
                match self.line_ending {
                    SendLineEnding::None => tr_shared(locale, "tooltip.line_ending_none"),
                    SendLineEnding::CrLf => tr_shared(locale, "tooltip.line_ending_crlf"),
                    SendLineEnding::Lf => tr_shared(locale, "tooltip.line_ending_lf"),
                },
                Some(TransitionFlag {
                    active: self.line_ending.is_active(),
                    epoch: self.tx_line_ending_flag.epoch,
                }),
                self.on_cycle_line_ending.clone(),
            ))
            .children(self.send_collapse.as_ref().map(|(collapsed, callback)| {
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .child(self.icon_tool_button(
                        "tx-tool-collapse",
                        if *collapsed {
                            LucideIcon::ChevronUp
                        } else {
                            LucideIcon::ChevronDown
                        },
                        tr_shared(
                            locale,
                            if *collapsed {
                                "tooltip.send_expand"
                            } else {
                                "tooltip.send_collapse"
                            },
                        ),
                        None,
                        callback.clone(),
                    ))
            }));
        let drawer = v_flex()
            .id("receive-toolbar-drawer")
            .w_full()
            .bg(self.theme.bg_strip)
            .border_1()
            .border_color(self.theme.border_card);
        let drawer = if collapsed {
            // The toolbar floats above the strip, so it carries the shadow
            // (the expanded card's shadow, mirrored downward).
            let (alpha, y, blur) = send_card_shadow();
            drawer.rounded(px(10.)).shadow(vec![BoxShadow {
                color: gpui_kit::black().opacity(alpha),
                offset: point(px(0.), px(-y)),
                blur_radius: px(blur),
                spread_radius: px(0.),
                inset: false,
            }])
        } else {
            drawer.rounded_t(px(10.)).border_b_0()
        };
        let toolbar = div().w_full().flex_shrink_0().px_4().child(
            drawer
                .children(self.filter_panel.map(|panel| {
                    div()
                        .w_full()
                        .px_2()
                        .pt_1()
                        .child(panel)
                        .child(div().h(px(1.)).mt_1().bg(self.theme.border_card))
                }))
                .child(tools),
        );
        // Collapsed: the strip below is a later sibling and would paint over the
        // toolbar's shadow, so paint the toolbar after it (layout is unchanged).
        if collapsed {
            deferred(toolbar).into_any_element()
        } else {
            toolbar.into_any_element()
        }
    }
}
