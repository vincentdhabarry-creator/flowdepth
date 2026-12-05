use super::config_message;
use crate::screen::dashboard::pane::Message;
use crate::widget::pick_list;
use data::chart::kline::{
    Config, CvdConfig,
    cvd::{CvdReset, CvdStyle},
};
use iced::{
    Element,
    widget::{checkbox, column, pane_grid, row, text},
};

pub(super) fn view(pane: pane_grid::Pane, cfg: Config) -> Element<'static, Message> {
    let cvd = cfg.cvd;
    let update = move |cvd: CvdConfig| config_message(pane, Config { cvd, ..cfg });

    let style = pick_list(CvdStyle::ALL, Some(cvd.style), move |style| {
        update(CvdConfig { style, ..cvd })
    });
    let reset = pick_list(
        CvdReset::ALL,
        Some(cvd.session_reset),
        move |session_reset| {
            update(CvdConfig {
                session_reset,
                ..cvd
            })
        },
    );
    let change_bars = checkbox(cvd.show_change_bars)
        .label("Show change bars")
        .on_toggle(move |show_change_bars| {
            update(CvdConfig {
                show_change_bars,
                ..cvd
            })
        });

    let summary = match cvd.session_reset {
        CvdReset::DailyUtc => "Cumulative delta restarts from zero at 00:00 UTC each session.",
        CvdReset::Never => "Continuous cumulative delta across the loaded history.",
    };

    column![
        row![text("Style").size(12), style].spacing(8),
        row![text("Reset").size(12), reset].spacing(8),
        change_bars,
        text(summary).size(12),
        text(
            "Candles show the cumulative value before and after each bar. Intrabar extremes \
             are unknown, so no wicks are drawn. Change bars use an independent scale."
        )
        .size(12),
        text("Directional buy and sell volume is required. Missing directional data creates gaps.")
            .size(12),
    ]
    .spacing(12)
    .into()
}
