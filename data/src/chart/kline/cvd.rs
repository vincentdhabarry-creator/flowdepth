//! Native cumulative volume delta used when the CVD panel is drawn as candles
//! or resets every UTC session. The default line without reset keeps using the
//! unchanged upstream script; this module reproduces its accumulation rules so
//! both paths agree on every bar:
//!
//! - delta is buy volume minus sell volume;
//! - a bar without directional volume is a gap and does not change the sum;
//! - live bars may use partial trade-derived volume, closed bars may not.
//!
//! Candles are body-only: the open is the cumulative value before the bar, the
//! close the value after it. Footprint data is grouped by price rather than by
//! time, so intrabar extremes are unknown and no wick is inferred.
use super::{KlineDataPoint, TradeCoverage};
use crate::chart::{BasisSeries, PlotData};
use exchange::unit::Qty;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MS_PER_UTC_DAY: u64 = 86_400_000;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
pub enum CvdStyle {
    #[default]
    Line,
    Candles,
}

impl CvdStyle {
    pub const ALL: [Self; 2] = [Self::Line, Self::Candles];
}

impl std::fmt::Display for CvdStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Line => "Line",
            Self::Candles => "Candles",
        })
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
pub enum CvdReset {
    #[default]
    Never,
    /// Restart accumulation at 00:00 UTC.
    DailyUtc,
}

impl CvdReset {
    pub const ALL: [Self; 2] = [Self::Never, Self::DailyUtc];
}

impl std::fmt::Display for CvdReset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Never => "Never",
            Self::DailyUtc => "Every session (00:00 UTC)",
        })
    }
}

/// One bar of cumulative volume delta. `high`/`low` are the body extremes.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct CvdBar {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// Buy minus sell volume of this bar (`close - open`).
    pub delta: f64,
}

impl CvdBar {
    fn from_open_delta(open: f64, delta: f64) -> Self {
        let close = open + delta;
        Self {
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            delta,
        }
    }
}

/// Per-bar input of the accumulation: bar open time and its delta, `None`
/// when the bar has no directional volume.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct CvdInput {
    pub time_ms: u64,
    pub delta: Option<f64>,
}

fn utc_day(time_ms: u64) -> u64 {
    time_ms / MS_PER_UTC_DAY
}

/// Accumulates bar deltas in input order. The output has one entry per input;
/// gaps (`None` delta or a non-finite delta) produce `None` and leave the
/// running sum unchanged. With [`CvdReset::DailyUtc`] the sum restarts from
/// zero at the first bar whose open time falls on a new UTC day, even when
/// the bars around midnight are gaps.
pub fn accumulate(inputs: &[CvdInput], reset: CvdReset) -> Vec<Option<CvdBar>> {
    let mut cumulative = 0.0;
    let mut session: Option<u64> = None;
    inputs
        .iter()
        .map(|input| {
            if reset == CvdReset::DailyUtc {
                let day = utc_day(input.time_ms);
                if session.is_some_and(|current| current != day) {
                    cumulative = 0.0;
                }
                session = Some(day);
            }
            let delta = input.delta.filter(|delta| delta.is_finite())?;
            let bar = CvdBar::from_open_delta(cumulative, delta);
            cumulative = bar.close;
            Some(bar)
        })
        .collect()
}

/// Directional buy/sell volume of a time-based bar. Exchange-provided values
/// win; otherwise the footprint supplies them when the bar's trade coverage is
/// complete, or when it is the live bar (`current`).
pub fn directional_volume(dp: &KlineDataPoint, current: bool) -> Option<(Qty, Qty)> {
    dp.kline.volume.buy_sell().or_else(|| {
        let usable = !dp.footprint.trades.is_empty()
            && (dp.trade_coverage == TradeCoverage::Complete || current);
        usable.then(|| {
            dp.footprint
                .trades
                .values()
                .fold((Qty::ZERO, Qty::ZERO), |(buy, sell), trades| {
                    (buy + trades.buy_qty, sell + trades.sell_qty)
                })
        })
    })
}

fn delta_of((buy, sell): (Qty, Qty)) -> f64 {
    buy.to_f64() - sell.to_f64()
}

/// Inputs for a chart source, in chart order. Tick-based bars use only
/// exchange-provided directional volume, like the upstream script.
pub fn inputs_from_source(source: &PlotData<KlineDataPoint>) -> Vec<(u64, CvdInput)> {
    match source {
        PlotData::TimeBased(series) => {
            let latest = series.datapoints.last_key_value().map(|(time, _)| *time);
            series
                .datapoints
                .iter()
                .map(|(&time, dp)| {
                    let input = CvdInput {
                        time_ms: dp.kline.time.as_u64(),
                        delta: directional_volume(dp, Some(time) == latest).map(delta_of),
                    };
                    (time.as_u64(), input)
                })
                .collect()
        }
        PlotData::TickBased(series) => series
            .datapoints
            .iter()
            .enumerate()
            .map(|(index, dp)| {
                let input = CvdInput {
                    time_ms: dp.kline.time.as_u64(),
                    delta: dp.kline.volume.buy_sell().map(delta_of),
                };
                (index as u64, input)
            })
            .collect(),
    }
}

/// Native CVD series keyed like the chart source. Entries with `None` are
/// gaps and break the drawn line, matching the upstream script output.
#[derive(Debug, Default)]
pub struct NativeCvdSeries {
    pub output: BasisSeries<Option<CvdBar>>,
    pub directional_volume_available: bool,
}

impl NativeCvdSeries {
    /// Recomputes the whole series. Accumulation is linear in the loaded
    /// history, so a full replay keeps corrections, pruning and basis changes
    /// consistent without incremental state.
    pub fn sync(&mut self, source: &PlotData<KlineDataPoint>, reset: CvdReset) {
        let keyed = inputs_from_source(source);
        let inputs: Vec<CvdInput> = keyed.iter().map(|(_, input)| *input).collect();
        let bars = accumulate(&inputs, reset);
        self.directional_volume_available = inputs.iter().any(|input| input.delta.is_some());
        let entries = keyed.iter().map(|(key, _)| *key).zip(bars);
        self.output = match source {
            PlotData::TimeBased(_) => BasisSeries::Time(
                entries
                    .map(|(key, bar)| (key.into(), bar))
                    .collect::<BTreeMap<_, _>>(),
            ),
            PlotData::TickBased(_) => BasisSeries::Tick(entries.collect()),
        };
    }

    pub fn is_empty(&self) -> bool {
        match &self.output {
            BasisSeries::Time(values) => values.is_empty(),
            BasisSeries::Tick(values) => values.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = MS_PER_UTC_DAY;
    const MINUTE: u64 = 60_000;

    fn input(time_ms: u64, delta: Option<f64>) -> CvdInput {
        CvdInput { time_ms, delta }
    }

    fn closes(bars: &[Option<CvdBar>]) -> Vec<Option<f64>> {
        bars.iter().map(|bar| bar.map(|bar| bar.close)).collect()
    }

    #[test]
    fn accumulates_signed_deltas_across_bars() {
        let inputs = [
            input(0, Some(5.0)),
            input(MINUTE, Some(-8.0)),
            input(2 * MINUTE, Some(2.5)),
        ];
        let bars = accumulate(&inputs, CvdReset::Never);
        assert_eq!(closes(&bars), vec![Some(5.0), Some(-3.0), Some(-0.5)]);
        let second = bars[1].unwrap();
        assert_eq!(second.open, 5.0);
        assert_eq!(second.delta, -8.0);
    }

    #[test]
    fn candles_are_body_only_and_follow_delta_sign() {
        let bars = accumulate(
            &[input(0, Some(4.0)), input(MINUTE, Some(-6.0))],
            CvdReset::Never,
        );
        assert_eq!(
            bars[0],
            Some(CvdBar {
                open: 0.0,
                high: 4.0,
                low: 0.0,
                close: 4.0,
                delta: 4.0,
            })
        );
        assert_eq!(
            bars[1],
            Some(CvdBar {
                open: 4.0,
                high: 4.0,
                low: -2.0,
                close: -2.0,
                delta: -6.0,
            })
        );
    }

    #[test]
    fn never_reset_is_continuous_across_utc_midnight() {
        let inputs = [
            input(DAY - MINUTE, Some(5.0)),
            input(DAY, Some(-2.0)),
            input(DAY + MINUTE, Some(9.0)),
        ];
        let bars = accumulate(&inputs, CvdReset::Never);
        assert_eq!(closes(&bars), vec![Some(5.0), Some(3.0), Some(12.0)]);
    }

    #[test]
    fn daily_reset_restarts_from_zero_at_utc_midnight() {
        let inputs = [
            input(DAY - 2 * MINUTE, Some(5.0)),
            input(DAY - MINUTE, Some(3.0)),
            input(DAY, Some(-2.0)),
            input(DAY + MINUTE, Some(9.0)),
            input(2 * DAY, Some(1.0)),
        ];
        let bars = accumulate(&inputs, CvdReset::DailyUtc);
        assert_eq!(
            closes(&bars),
            vec![Some(5.0), Some(8.0), Some(-2.0), Some(7.0), Some(1.0)]
        );
        // The first bar of a session opens at zero, not at the previous close.
        assert_eq!(bars[2].unwrap().open, 0.0);
        assert_eq!(bars[4].unwrap().open, 0.0);
    }

    #[test]
    fn daily_reset_applies_when_midnight_bars_are_gaps() {
        let inputs = [
            input(DAY - MINUTE, Some(5.0)),
            input(DAY, None),
            input(DAY + MINUTE, Some(2.0)),
        ];
        let bars = accumulate(&inputs, CvdReset::DailyUtc);
        assert_eq!(closes(&bars), vec![Some(5.0), None, Some(2.0)]);
        assert_eq!(bars[2].unwrap().open, 0.0);
    }

    #[test]
    fn gaps_do_not_change_the_running_sum() {
        let inputs = [
            input(0, Some(3.0)),
            input(MINUTE, None),
            input(2 * MINUTE, Some(f64::NAN)),
            input(3 * MINUTE, Some(-2.0)),
        ];
        let bars = accumulate(&inputs, CvdReset::Never);
        assert_eq!(closes(&bars), vec![Some(3.0), None, None, Some(1.0)]);
        assert_eq!(bars[3].unwrap().open, 3.0);
    }

    fn kline(time_ms: u64, volume: exchange::Volume) -> exchange::Kline {
        exchange::Kline::new(
            time_ms,
            100.0,
            101.0,
            99.0,
            100.5,
            volume,
            exchange::unit::MinTicksize::from(0.01),
        )
    }

    fn buy_sell(buy: f64, sell: f64) -> exchange::Volume {
        exchange::Volume::BuySell(Qty::from_f64(buy), Qty::from_f64(sell))
    }

    #[test]
    fn sync_keys_bars_like_the_source_and_resets_at_midnight() {
        let step = exchange::unit::PriceStep {
            units: exchange::unit::Price::from_f64(0.1).units,
        };
        let klines = [
            kline(DAY - MINUTE, buy_sell(6.0, 1.0)),
            kline(DAY, exchange::Volume::TotalOnly(Qty::from_f64(4.0))),
            kline(DAY + MINUTE, buy_sell(1.0, 3.0)),
        ];
        let source = PlotData::TimeBased(crate::aggr::time::TimeSeries::<KlineDataPoint>::new(
            exchange::Timeframe::M1,
            step,
            &klines,
        ));

        let mut series = NativeCvdSeries::default();
        series.sync(&source, CvdReset::DailyUtc);
        assert!(series.directional_volume_available);
        let BasisSeries::Time(values) = &series.output else {
            panic!("time-based source must produce a time-based series");
        };
        let closes: Vec<_> = values.values().map(|bar| bar.map(|b| b.close)).collect();
        // Bar at midnight has no directional volume: a gap that still resets.
        assert_eq!(closes, vec![Some(5.0), None, Some(-2.0)]);
        assert!(values.contains_key(&exchange::UnixMs::new(DAY)));

        series.sync(&source, CvdReset::Never);
        let BasisSeries::Time(values) = &series.output else {
            panic!("time-based source must produce a time-based series");
        };
        let closes: Vec<_> = values.values().map(|bar| bar.map(|b| b.close)).collect();
        assert_eq!(closes, vec![Some(5.0), None, Some(3.0)]);
    }

    #[test]
    fn sync_without_directional_volume_reports_unavailable_data() {
        let step = exchange::unit::PriceStep {
            units: exchange::unit::Price::from_f64(0.1).units,
        };
        let klines = [kline(0, exchange::Volume::TotalOnly(Qty::from_f64(4.0)))];
        let source = PlotData::TimeBased(crate::aggr::time::TimeSeries::<KlineDataPoint>::new(
            exchange::Timeframe::M1,
            step,
            &klines,
        ));
        let mut series = NativeCvdSeries::default();
        series.sync(&source, CvdReset::Never);
        assert!(!series.directional_volume_available);
        assert!(!series.is_empty());
    }

    #[test]
    fn config_serde_defaults_and_round_trip() {
        use super::super::CvdConfig;
        let legacy: CvdConfig = serde_json::from_str(r#"{"show_change_bars":true}"#).unwrap();
        assert_eq!(legacy.style, CvdStyle::Line);
        assert_eq!(legacy.session_reset, CvdReset::Never);
        assert!(!legacy.uses_native());

        let configured = CvdConfig {
            show_change_bars: false,
            style: CvdStyle::Candles,
            session_reset: CvdReset::DailyUtc,
        };
        let json = serde_json::to_value(configured).unwrap();
        assert_eq!(json["style"], "Candles");
        assert_eq!(json["session_reset"], "DailyUtc");
        assert_eq!(
            serde_json::from_value::<CvdConfig>(json).unwrap(),
            configured
        );
        assert!(configured.uses_native());
        assert!(
            CvdConfig {
                session_reset: CvdReset::DailyUtc,
                ..CvdConfig::default()
            }
            .uses_native()
        );
        assert!(
            CvdConfig {
                style: CvdStyle::Candles,
                ..CvdConfig::default()
            }
            .uses_native()
        );
    }

    #[test]
    fn empty_input_produces_empty_output() {
        assert!(accumulate(&[], CvdReset::DailyUtc).is_empty());
    }

    #[test]
    fn zero_delta_bar_is_a_flat_body_not_a_gap() {
        let bars = accumulate(
            &[input(0, Some(2.0)), input(MINUTE, Some(0.0))],
            CvdReset::Never,
        );
        let flat = bars[1].expect("zero delta is data, not a gap");
        assert_eq!(
            (flat.open, flat.high, flat.low, flat.close),
            (2.0, 2.0, 2.0, 2.0)
        );
    }
}
