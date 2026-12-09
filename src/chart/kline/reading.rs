//! Plain-number summary of what a kline chart currently shows.
//!
//! The reading is built only from data the chart already holds (candles,
//! footprint trades, session profiles, VWAP, rendered bubbles). Nothing is
//! estimated: a section with no real data is left empty.

use super::*;
use serde::Serialize;

const READING_BARS: usize = 6;
const READING_BUBBLES: usize = 8;
const READING_SESSIONS: usize = 2;
const SESSION_LOOKBACK_MS: u64 = 36 * 60 * 60_000;
const READING_BUBBLE_WINDOW_MS: u64 = 60 * 60_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarketReading {
    pub ticker: String,
    pub timeframe: String,
    /// "Candles" or "Footprint".
    pub chart_kind: &'static str,
    /// When this reading was computed, in Unix milliseconds.
    pub generated_at_ms: u64,
    /// Open time of the latest candle, in Unix milliseconds.
    pub time_ms: u64,
    pub price: f64,
    pub vwap: Option<VwapReading>,
    /// Session volume profiles, newest first.
    pub sessions: Vec<SessionReading>,
    pub delta: DeltaReading,
    /// Latest candles, oldest first.
    pub bars: Vec<BarReading>,
    /// Large-order bubbles currently on the chart, newest first.
    pub bubbles: Vec<BubbleReading>,
    pub bubble_threshold: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct VwapReading {
    pub value: f64,
    pub upper: f64,
    pub lower: f64,
    pub upper_second: f64,
    pub lower_second: f64,
    /// Distance of the price from the VWAP, in first-band widths.
    pub price_in_bands: Option<f64>,
    pub coverage: Coverage,
}

/// How many candles of a window carry real trades. Levels computed from a
/// partly loaded window are not final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub candles: usize,
    pub candles_with_trades: usize,
}

impl Coverage {
    fn of(timeseries: &TimeSeries<KlineDataPoint>, from: u64, to_inclusive: u64) -> Self {
        let mut coverage = Coverage {
            candles: 0,
            candles_with_trades: 0,
        };
        if to_inclusive < from {
            return coverage;
        }
        for (_, dp) in timeseries
            .datapoints
            .range(UnixMs::new(from)..=UnixMs::new(to_inclusive))
        {
            coverage.candles += 1;
            if !dp.footprint.trades.is_empty() {
                coverage.candles_with_trades += 1;
            }
        }
        coverage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ValueLocation {
    AboveValue,
    InsideValue,
    BelowValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SessionReading {
    pub start_ms: u64,
    pub end_ms: u64,
    pub in_progress: bool,
    pub poc: f64,
    pub vah: f64,
    pub val: f64,
    pub high: f64,
    pub low: f64,
    pub price_location: ValueLocation,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DeltaReading {
    /// Buy minus sell volume since the VWAP anchor (the day by default).
    pub session: f64,
    /// Buy minus sell volume over `bars`.
    pub recent: f64,
    /// Price change over `bars`.
    pub recent_price_change: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BarReading {
    pub time_ms: u64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub delta: f64,
    /// False for the candle still forming: its signals can still change.
    pub closed: bool,
    /// Present on footprint charts only, where rows are wide enough to read.
    pub footprint: Option<FootprintReading>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootprintReading {
    pub poc: Option<f64>,
    pub buy_imbalances: usize,
    pub sell_imbalances: usize,
    /// `(low, high)` price runs of stacked buy imbalances.
    pub stacked_buy: Vec<(f64, f64)>,
    pub stacked_sell: Vec<(f64, f64)>,
    pub absorptions: Vec<AbsorptionReading>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AbsorptionKind {
    /// Heavy selling at the low that failed to push the bar lower.
    SellersAbsorbedAtLow,
    /// Heavy buying at the high that failed to push the bar higher.
    BuyersAbsorbedAtHigh,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AbsorptionReading {
    pub price: f64,
    pub kind: AbsorptionKind,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BubbleReading {
    pub time_ms: u64,
    pub price: f64,
    pub qty: f64,
    pub buy: bool,
    pub trade_count: usize,
    pub price_response: String,
}

fn value_location(price: f64, val: f64, vah: f64) -> ValueLocation {
    if price > vah {
        ValueLocation::AboveValue
    } else if price < val {
        ValueLocation::BelowValue
    } else {
        ValueLocation::InsideValue
    }
}

fn price_in_bands(price: f64, vwap: f64, upper: f64) -> Option<f64> {
    let band = upper - vwap;
    (band > 0.0).then(|| (price - vwap) / band)
}

fn footprint_reading(
    footprint: &KlineTrades,
    kline: &Kline,
    step: PriceStep,
    imbalance: (usize, Option<usize>, bool),
) -> Option<FootprintReading> {
    if footprint.trades.is_empty() {
        return None;
    }
    let (threshold, color_scale, ignore_zeros) = imbalance;
    let mut buy_prices = Vec::new();
    let mut sell_prices = Vec::new();
    for (price, group) in &footprint.trades {
        let is_imbalanced = |side: ImbalanceSide, qty: f64| {
            side.color_alpha(
                footprint,
                *price,
                qty,
                step,
                threshold,
                color_scale,
                ignore_zeros,
            )
            .is_some()
        };
        if is_imbalanced(ImbalanceSide::Buy, group.buy_qty.to_f64()) {
            buy_prices.push(*price);
        }
        if is_imbalanced(ImbalanceSide::Sell, group.sell_qty.to_f64()) {
            sell_prices.push(*price);
        }
    }
    let runs = |prices: &[Price]| {
        stacked_imbalance_runs(prices.to_vec(), step)
            .into_iter()
            .map(|(low, high)| (low.to_f64(), high.to_f64()))
            .collect::<Vec<_>>()
    };
    let poc = footprint
        .trades
        .iter()
        .max_by(|a, b| {
            a.1.total_qty()
                .to_f64()
                .total_cmp(&b.1.total_qty().to_f64())
                .then(b.0.cmp(a.0))
        })
        .map(|(price, _)| price.to_f64());

    Some(FootprintReading {
        poc,
        buy_imbalances: buy_prices.len(),
        sell_imbalances: sell_prices.len(),
        stacked_buy: runs(&buy_prices),
        stacked_sell: runs(&sell_prices),
        absorptions: footprint_absorptions(footprint, kline)
            .into_iter()
            .map(|(price, side)| AbsorptionReading {
                price: price.to_f64(),
                kind: match side {
                    ImbalanceSide::Sell => AbsorptionKind::SellersAbsorbedAtLow,
                    ImbalanceSide::Buy => AbsorptionKind::BuyersAbsorbedAtHigh,
                },
            })
            .collect(),
    })
}

impl KlineChart {
    /// Summary of the latest market state, or `None` when the chart has no
    /// time-based candles yet.
    pub fn market_reading(&self) -> Option<MarketReading> {
        let PlotData::TimeBased(timeseries) = &self.data_source else {
            return None;
        };
        let latest = timeseries.latest_kline()?;
        let latest_ms = latest.time.as_u64();
        let price = latest.close.to_f64();
        let step = self.chart.tick_size;
        let now_ms = UnixMs::now().as_u64();
        let timeframe_ms = timeseries.interval.to_milliseconds();

        let imbalance = match &self.kind {
            KlineChartKind::Footprint { studies, .. } => Some(
                studies
                    .iter()
                    .find_map(|study| match study {
                        FootprintStudy::Imbalance {
                            threshold,
                            color_scale,
                            ignore_zeros,
                        } => Some((*threshold, *color_scale, *ignore_zeros)),
                        _ => None,
                    })
                    .unwrap_or(ORDERFLOW_DEFAULT_IMBALANCE),
            ),
            _ => None,
        };

        let mut bars: Vec<BarReading> = timeseries
            .datapoints
            .iter()
            .rev()
            .take(READING_BARS)
            .map(|(_, dp)| BarReading {
                time_ms: dp.kline.time.as_u64(),
                open: dp.kline.open.to_f64(),
                high: dp.kline.high.to_f64(),
                low: dp.kline.low.to_f64(),
                close: dp.kline.close.to_f64(),
                volume: dp.kline.volume.total().to_f64(),
                delta: dp.volume_delta().to_f64(),
                closed: dp.kline.time.as_u64().saturating_add(timeframe_ms) <= now_ms,
                footprint: imbalance.and_then(|imbalance| {
                    footprint_reading(&dp.footprint, &dp.kline, step, imbalance)
                }),
            })
            .collect();
        bars.reverse();

        let vwap_config = self.visual_config.vwap;
        let session_start = align_session_start(latest_ms, vwap_config.anchor.milliseconds());
        let vwap = self
            .indicator_enabled(KlineIndicator::Vwap)
            .then(|| build_vwap_sessions(&self.data_source, latest_ms, latest_ms, &vwap_config))
            .and_then(|sessions| sessions.last().and_then(|points| points.last().copied()))
            .map(|point| {
                let value = point.value.to_f64();
                let upper = point.upper.to_f64();
                VwapReading {
                    value,
                    upper,
                    lower: point.lower.to_f64(),
                    upper_second: point.upper_second.to_f64(),
                    lower_second: point.lower_second.to_f64(),
                    price_in_bands: price_in_bands(price, value, upper),
                    coverage: Coverage::of(timeseries, session_start, latest_ms),
                }
            });

        let sessions = if self.indicator_enabled(KlineIndicator::SessionVolumeProfile) {
            let mut profiles = build_session_profiles(
                &self.data_source,
                latest_ms.saturating_sub(SESSION_LOOKBACK_MS),
                latest_ms,
                step,
                &self.visual_config.session_volume_profile,
            );
            profiles.reverse();
            profiles
                .into_iter()
                .take(READING_SESSIONS)
                .map(|profile| {
                    let vah = profile.vah.to_f64();
                    let val = profile.val.to_f64();
                    SessionReading {
                        start_ms: profile.start,
                        end_ms: profile.end,
                        in_progress: latest_ms < profile.end,
                        poc: profile.poc.to_f64(),
                        vah,
                        val,
                        high: profile.high.to_f64(),
                        low: profile.low.to_f64(),
                        price_location: value_location(price, val, vah),
                        coverage: Coverage::of(
                            timeseries,
                            profile.start,
                            profile.end.saturating_sub(1).min(latest_ms),
                        ),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let session_delta: f64 = timeseries
            .datapoints
            .range(UnixMs::new(session_start)..=UnixMs::new(latest_ms))
            .map(|(_, dp)| dp.volume_delta().to_f64())
            .sum();
        let delta = DeltaReading {
            session: session_delta,
            recent: bars.iter().map(|bar| bar.delta).sum(),
            recent_price_change: bars.first().map_or(0.0, |first| price - first.open),
        };

        // The bubble cache is only refreshed while bubbles are drawn.
        let bubbles_from = latest_ms.saturating_sub(READING_BUBBLE_WINDOW_MS);
        let rendered = if self.indicator_enabled(KlineIndicator::VolumeBubbles) {
            self.rendered_volume_bubbles.borrow().clone()
        } else {
            Vec::new()
        };
        let mut bubbles: Vec<BubbleReading> = rendered
            .iter()
            .filter(|bubble| bubble.cluster.weighted_time.as_u64() >= bubbles_from)
            .map(|bubble| BubbleReading {
                time_ms: bubble.cluster.weighted_time.as_u64(),
                price: bubble.cluster.vwap_price.to_f64(),
                qty: bubble.cluster.total_qty.to_f64(),
                buy: bubble.cluster.buy_qty >= bubble.cluster.sell_qty,
                trade_count: bubble.cluster.trade_count,
                price_response: format!("{:?}", bubble.price_response),
            })
            .collect();
        bubbles.sort_by(|a, b| b.time_ms.cmp(&a.time_ms));
        bubbles.truncate(READING_BUBBLES);

        Some(MarketReading {
            ticker: self.chart.ticker_info.ticker.to_string(),
            timeframe: timeseries.interval.to_string(),
            chart_kind: match self.kind {
                KlineChartKind::Candles => "Candles",
                KlineChartKind::Footprint { .. } => "Footprint",
            },
            generated_at_ms: now_ms,
            time_ms: latest_ms,
            price,
            vwap,
            sessions,
            delta,
            bars,
            bubbles,
            bubble_threshold: self.volume_bubble_qty_scale().current_threshold,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_is_located_against_the_value_area() {
        assert_eq!(
            value_location(105.0, 90.0, 100.0),
            ValueLocation::AboveValue
        );
        assert_eq!(
            value_location(95.0, 90.0, 100.0),
            ValueLocation::InsideValue
        );
        assert_eq!(
            value_location(100.0, 90.0, 100.0),
            ValueLocation::InsideValue
        );
        assert_eq!(value_location(85.0, 90.0, 100.0), ValueLocation::BelowValue);
    }

    #[test]
    fn price_distance_is_expressed_in_band_widths() {
        assert_eq!(price_in_bands(110.0, 100.0, 105.0), Some(2.0));
        assert_eq!(price_in_bands(97.5, 100.0, 105.0), Some(-0.5));
        assert_eq!(price_in_bands(110.0, 100.0, 100.0), None);
    }
}
