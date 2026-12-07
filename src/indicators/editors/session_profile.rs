use super::config_message;
use crate::screen::dashboard::pane::Message;
use crate::widget::{labeled_slider, pick_list};
use data::chart::kline::{
    Config as KlineConfig, SessionHours, SessionProfileInterval, SessionProfileMode,
    SessionProfilePlacement, SessionTimezone, SessionVolumeProfileConfig,
};
use iced::{
    Element,
    widget::{checkbox, column, pane_grid, row, text},
};

/// Session times offered in the editor, every 15 minutes.
const TIME_STEP_MINUTES: u16 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SessionTime(u16);

impl std::fmt::Display for SessionTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

fn session_times() -> Vec<SessionTime> {
    (0..SessionHours::MINUTES_PER_DAY)
        .step_by(usize::from(TIME_STEP_MINUTES))
        .map(SessionTime)
        .collect()
}

fn with_hours(
    cfg: KlineConfig,
    svp: SessionVolumeProfileConfig,
    custom_hours: SessionHours,
) -> KlineConfig {
    KlineConfig {
        session_volume_profile: SessionVolumeProfileConfig {
            custom_hours,
            ..svp
        },
        ..cfg
    }
}

pub(super) fn view<'a>(pane: pane_grid::Pane, cfg: KlineConfig) -> Element<'a, Message> {
    let mut sections = column![];

    let svp = cfg.session_volume_profile;
    let hours = svp.custom_hours;
    let custom = checkbox(hours.enabled)
        .label("Custom session hours")
        .on_toggle(move |enabled| {
            config_message(
                pane,
                with_hours(cfg, svp, SessionHours { enabled, ..hours }),
            )
        });
    let start = pick_list(
        session_times(),
        Some(SessionTime(hours.start_minute)),
        move |SessionTime(start_minute)| {
            config_message(
                pane,
                with_hours(
                    cfg,
                    svp,
                    SessionHours {
                        start_minute,
                        ..hours
                    },
                ),
            )
        },
    );
    let end = pick_list(
        session_times(),
        Some(SessionTime(hours.end_minute)),
        move |SessionTime(end_minute)| {
            config_message(
                pane,
                with_hours(
                    cfg,
                    svp,
                    SessionHours {
                        end_minute,
                        ..hours
                    },
                ),
            )
        },
    );
    let timezone = pick_list(
        SessionTimezone::ALL,
        Some(hours.timezone),
        move |timezone| {
            config_message(
                pane,
                with_hours(cfg, svp, SessionHours { timezone, ..hours }),
            )
        },
    );
    let interval = pick_list(
        SessionProfileInterval::ALL,
        Some(svp.interval),
        move |interval| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        interval,
                        ..svp
                    },
                    ..cfg
                },
            )
        },
    );
    let placement = pick_list(
        SessionProfilePlacement::ALL,
        Some(svp.placement),
        move |placement| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        placement,
                        ..svp
                    },
                    ..cfg
                },
            )
        },
    );
    let mode = pick_list(SessionProfileMode::ALL, Some(svp.mode), move |mode| {
        config_message(
            pane,
            KlineConfig {
                session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                    mode,
                    ..svp
                },
                ..cfg
            },
        )
    });
    let width = labeled_slider(
        "Width",
        10.0..=90.0,
        svp.width_percent,
        move |width_percent| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        width_percent,
                        ..svp
                    },
                    ..cfg
                },
            )
        },
        |v| format!("{v:.0}%"),
        Some(1.0),
    );
    let value_area = labeled_slider(
        "Value area",
        50.0..=95.0,
        svp.value_area_percent,
        move |value_area_percent| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        value_area_percent,
                        ..svp
                    },
                    ..cfg
                },
            )
        },
        |v| format!("{v:.0}%"),
        Some(1.0),
    );
    let rows = labeled_slider(
        "Ticks / row",
        1.0..=50.0,
        svp.row_size_ticks as f32,
        move |v| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        row_size_ticks: v as u16,
                        ..svp
                    },
                    ..cfg
                },
            )
        },
        |v| format!("{v:.0}"),
        Some(1.0),
    );
    let poc = checkbox(svp.show_poc)
        .label("POC")
        .on_toggle(move |show_poc| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        show_poc,
                        ..svp
                    },
                    ..cfg
                },
            )
        });
    let va = checkbox(svp.show_value_area)
        .label("VAH / VAL")
        .on_toggle(move |show_value_area| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        show_value_area,
                        ..svp
                    },
                    ..cfg
                },
            )
        });
    let vwap = checkbox(svp.show_vwap)
        .label("Session VWAP level")
        .on_toggle(move |show_vwap| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        show_vwap,
                        ..svp
                    },
                    ..cfg
                },
            )
        });
    let hi_lo = checkbox(svp.show_session_high_low)
        .label("Session high / low")
        .on_toggle(move |show_session_high_low| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: data::chart::kline::SessionVolumeProfileConfig {
                        show_session_high_low,
                        ..svp
                    },
                    ..cfg
                },
            )
        });
    let bars = checkbox(svp.show_bars)
        .label("Profile bars")
        .on_toggle(move |show_bars| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: SessionVolumeProfileConfig { show_bars, ..svp },
                    ..cfg
                },
            )
        });
    let extend = checkbox(svp.extend_levels)
        .label("Extend levels to next session")
        .on_toggle(move |extend_levels| {
            config_message(
                pane,
                KlineConfig {
                    session_volume_profile: SessionVolumeProfileConfig {
                        extend_levels,
                        ..svp
                    },
                    ..cfg
                },
            )
        });
    let session = if hours.enabled {
        column![
            custom,
            row![text("From"), start, text("to"), end].spacing(6),
            timezone
        ]
    } else {
        column![custom, interval]
    };
    sections = sections.push(
        column![
            session.spacing(6),
            placement,
            mode,
            width,
            value_area,
            rows,
            row![poc, va].spacing(8),
            vwap,
            hi_lo,
            bars,
            extend
        ]
        .spacing(6),
    );

    sections.into()
}
