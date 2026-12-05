//! CVD panel runtime. The default settings (line, no reset) delegate to the
//! unchanged upstream script through [`ScriptedIndicator`]; candles or a UTC
//! session reset switch to the native series from `data::chart::kline::cvd`.
use super::{
    AvailabilityCause, BasisSeriesExt, FetchCtx, IndicatorAvailability, KlineIndicatorImpl,
    scripted::ScriptedIndicator,
};
use crate::chart::{
    Caches, Message, ViewState,
    indicator::{
        indicator_row,
        plot::{Plot, PlotTooltip, Series, TooltipFn, YScale},
    },
};
use crate::connector::fetcher::FetchRange;
use data::chart::{
    PlotData,
    kline::{
        Config, CvdConfig, KlineDataPoint,
        cvd::{CvdBar, CvdStyle, NativeCvdSeries},
        scripted::{ScriptKind, cvd_line_width},
    },
};
use exchange::{Kline, Trade};
use iced::{
    Point, Size, Theme,
    widget::canvas::{self, Path, Stroke},
};
use std::ops::RangeInclusive;

/// Vertical padding added above and below the visible CVD range.
const Y_PADDING_RATIO: f32 = 0.08;
/// Minimum padding so a flat series still gets a usable scale.
const MIN_Y_PADDING: f32 = 0.01;
/// Candle and change-bar width relative to one bar slot.
const BAR_WIDTH_RATIO: f32 = 0.8;

pub struct CvdIndicator {
    upstream: ScriptedIndicator,
    native: NativeCvdSeries,
    config: CvdConfig,
    cache: Caches,
}

impl CvdIndicator {
    pub fn new() -> Self {
        Self {
            upstream: ScriptedIndicator::new(ScriptKind::Cvd),
            native: NativeCvdSeries::default(),
            config: CvdConfig::default(),
            cache: Caches::default(),
        }
    }

    fn native_active(&self) -> bool {
        self.config.uses_native()
    }
}

impl KlineIndicatorImpl for CvdIndicator {
    fn clear_all_caches(&mut self) {
        self.cache.clear_all();
        self.upstream.clear_all_caches();
    }

    fn clear_crosshair_caches(&mut self) {
        self.cache.clear_crosshair();
        self.upstream.clear_crosshair_caches();
    }

    fn element<'a>(
        &'a self,
        chart: &'a ViewState,
        labels: bool,
        range: RangeInclusive<u64>,
    ) -> iced::Element<'a, Message> {
        if !self.native_active() {
            return self.upstream.element(chart, labels, range);
        }
        indicator_row(
            chart,
            &self.cache,
            labels,
            CvdPlot {
                style: self.config.style,
                show_change_bars: self.config.show_change_bars,
                line_width: cvd_line_width(),
            },
            self.native.output.as_plot_series(),
            range,
        )
    }

    fn availability(&self, chart: &ViewState) -> IndicatorAvailability {
        if !self.native_active() {
            return self.upstream.availability(chart);
        }
        if self.native.directional_volume_available {
            IndicatorAvailability::Available
        } else if self.native.is_empty() {
            IndicatorAvailability::Unknown
        } else {
            IndicatorAvailability::Unavailable(AvailabilityCause::TradeData)
        }
    }

    fn unavailable_message(&self, chart: &ViewState, indicator: &str) -> Option<String> {
        if self.native_active() {
            self.availability(chart).unavailable_message(indicator)
        } else {
            self.upstream.unavailable_message(chart, indicator)
        }
    }

    fn fetch_range(&mut self, ctx: &FetchCtx) -> Option<FetchRange> {
        self.upstream.fetch_range(ctx)
    }

    fn rebuild_from_source(&mut self, source: &PlotData<KlineDataPoint>) {
        if self.native_active() {
            self.native.sync(source, self.config.session_reset);
        } else {
            self.native = NativeCvdSeries::default();
            self.upstream.rebuild_from_source(source);
        }
        self.clear_all_caches();
    }

    fn on_insert_klines(&mut self, _klines: &[Kline], source: &PlotData<KlineDataPoint>) {
        self.rebuild_from_source(source);
    }

    fn on_insert_trades(
        &mut self,
        _trades: &[Trade],
        _old_dp_len: usize,
        source: &PlotData<KlineDataPoint>,
    ) {
        self.rebuild_from_source(source);
    }

    fn on_ticksize_change(&mut self, source: &PlotData<KlineDataPoint>) {
        self.rebuild_from_source(source);
    }

    fn on_basis_change(&mut self, source: &PlotData<KlineDataPoint>) {
        self.rebuild_from_source(source);
    }

    fn on_config_changed(&mut self, config: &Config) {
        self.config = config.cvd;
        self.upstream.on_config_changed(config);
    }
}

struct CvdPlot {
    style: CvdStyle,
    show_change_bars: bool,
    line_width: f32,
}

fn padded((min, max): (f32, f32)) -> (f32, f32) {
    let padding = ((max - min) * Y_PADDING_RATIO).max(MIN_Y_PADDING);
    (min - padding, max + padding)
}

fn finite(value: f64) -> Option<f32> {
    let value = value as f32;
    value.is_finite().then_some(value)
}

/// Visible extents of the cumulative series: closes for the line, body
/// extremes for candles.
fn cumulative_extents<S: Series<Y = Option<CvdBar>>>(
    style: CvdStyle,
    series: &S,
    range: RangeInclusive<u64>,
) -> Option<(f32, f32)> {
    let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
    series.for_each_in(range, |_, bar| {
        let Some(bar) = bar else { return };
        let (low, high) = match style {
            CvdStyle::Line => (bar.close, bar.close),
            CvdStyle::Candles => (bar.low, bar.high),
        };
        if let (Some(low), Some(high)) = (finite(low), finite(high)) {
            min = min.min(low);
            max = max.max(high);
        }
    });
    min.is_finite().then(|| padded((min, max)))
}

/// Independent extents of the per-bar change bars, always including zero.
fn change_extents<S: Series<Y = Option<CvdBar>>>(
    series: &S,
    range: RangeInclusive<u64>,
) -> Option<(f32, f32)> {
    let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
    series.for_each_in(range, |_, bar| {
        if let Some(delta) = bar.and_then(|bar| finite(bar.delta)) {
            min = min.min(delta);
            max = max.max(delta);
        }
    });
    min.is_finite()
        .then(|| padded((min.min(0.0), max.max(0.0))))
}

impl<S: Series<Y = Option<CvdBar>>> Plot<S> for CvdPlot {
    fn y_extents(&self, series: &S, range: RangeInclusive<u64>) -> Option<(f32, f32)> {
        cumulative_extents(self.style, series, range)
    }

    fn draw(
        &self,
        frame: &mut canvas::Frame,
        chart: &ViewState,
        theme: &Theme,
        series: &S,
        range: RangeInclusive<u64>,
        scale: &YScale,
    ) {
        let palette = theme.palette();
        let up = palette.success.base.color;
        let down = palette.danger.base.color;
        let width = (chart.cell_width * BAR_WIDTH_RATIO).max(1.0);

        // Change bars first, on their own scale, so they never cover the CVD.
        if self.show_change_bars
            && let Some((min, max)) = change_extents(series, range.clone())
        {
            let change_scale = YScale {
                min,
                max,
                px_height: scale.px_height,
            };
            let zero = change_scale.to_y(0.0);
            series.for_each_in(range.clone(), |key, bar| {
                let Some(delta) = bar.and_then(|bar| finite(bar.delta)) else {
                    return;
                };
                let x = chart.interval_to_x(key);
                let y = change_scale.to_y(delta);
                frame.fill_rectangle(
                    Point::new(x - width / 2.0, y.min(zero)),
                    Size::new(width, (y - zero).abs().max(1.0)),
                    if delta >= 0.0 { up } else { down },
                );
            });
        }

        match self.style {
            CvdStyle::Candles => {
                series.for_each_in(range, |key, bar| {
                    let Some(bar) = bar else { return };
                    let (Some(open), Some(close)) = (finite(bar.open), finite(bar.close)) else {
                        return;
                    };
                    let x = chart.interval_to_x(key);
                    let (y_open, y_close) = (scale.to_y(open), scale.to_y(close));
                    frame.fill_rectangle(
                        Point::new(x - width / 2.0, y_open.min(y_close)),
                        Size::new(width, (y_open - y_close).abs().max(1.0)),
                        if bar.delta >= 0.0 { up } else { down },
                    );
                });
            }
            CvdStyle::Line => {
                let stroke = Stroke::default()
                    .with_color(palette.primary.strong.color)
                    .with_width(self.line_width);
                let mut previous: Option<Point> = None;
                series.for_each_in(range, |key, bar| {
                    let Some(close) = bar.and_then(|bar| finite(bar.close)) else {
                        previous = None;
                        return;
                    };
                    let point = Point::new(chart.interval_to_x(key), scale.to_y(close));
                    if let Some(previous) = previous {
                        frame.stroke(&Path::line(previous, point), stroke);
                    }
                    previous = Some(point);
                });
            }
        }
    }

    fn tooltip_fn(&self) -> Option<&TooltipFn<Option<CvdBar>>> {
        None
    }

    fn tooltip(
        &self,
        bar: &Option<CvdBar>,
        _next: Option<&Option<CvdBar>>,
        _theme: &Theme,
    ) -> Option<PlotTooltip> {
        let bar = (*bar)?;
        Some(PlotTooltip::new(cvd_tooltip_text(
            &bar,
            self.style,
            self.show_change_bars,
        )))
    }

    fn is_point_valid(&self, bar: &Option<CvdBar>) -> bool {
        bar.is_some()
    }
}

fn cvd_tooltip_text(bar: &CvdBar, style: CvdStyle, show_change_bars: bool) -> String {
    let fmt = data::util::format_with_commas;
    let mut lines = match style {
        CvdStyle::Line => vec![format!("CVD: {}", fmt(bar.close))],
        CvdStyle::Candles => vec![
            format!("CVD open: {}", fmt(bar.open)),
            format!("CVD close: {}", fmt(bar.close)),
        ],
    };
    if show_change_bars || style == CvdStyle::Candles {
        lines.push(format!("CVD change: {}", fmt(bar.delta)));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn bar(open: f64, close: f64) -> CvdBar {
        CvdBar {
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            delta: close - open,
        }
    }

    fn series() -> BTreeMap<u64, Option<CvdBar>> {
        [
            (0, Some(bar(0.0, 100.0))),
            (1, None),
            (2, Some(bar(100.0, 40.0))),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn candle_extents_cover_body_extremes_and_skip_gaps() {
        let values = series();
        let (min, max) = cumulative_extents(CvdStyle::Candles, &&values, 0..=2).unwrap();
        assert!(min < 0.0 && max > 100.0);
        let (min, max) = cumulative_extents(CvdStyle::Line, &&values, 0..=2).unwrap();
        assert!(min > 30.0 && min < 40.0, "line uses closes only: {min}");
        assert!(max > 100.0 && max < 110.0);
    }

    #[test]
    fn change_extents_are_independent_and_include_zero() {
        let values = series();
        let (min, max) = change_extents(&&values, 0..=2).unwrap();
        assert!(min < -60.0 && max > 100.0);
        let only_gaps: BTreeMap<u64, Option<CvdBar>> = [(0, None)].into_iter().collect();
        assert!(change_extents(&&only_gaps, 0..=0).is_none());
        assert!(cumulative_extents(CvdStyle::Line, &&only_gaps, 0..=0).is_none());
    }

    fn source() -> PlotData<KlineDataPoint> {
        let kline = Kline::new(
            0u64,
            100.0,
            101.0,
            99.0,
            100.5,
            exchange::Volume::BuySell(
                exchange::unit::Qty::from_f64(6.0),
                exchange::unit::Qty::from_f64(2.0),
            ),
            exchange::unit::MinTicksize::from(0.01),
        );
        let step = exchange::unit::PriceStep {
            units: exchange::unit::Price::from_f64(0.1).units,
        };
        PlotData::TimeBased(data::aggr::time::TimeSeries::<KlineDataPoint>::new(
            exchange::Timeframe::M1,
            step,
            &[kline],
        ))
    }

    fn with_cvd(cvd: CvdConfig) -> Config {
        Config {
            cvd,
            ..Config::default()
        }
    }

    #[test]
    fn switches_between_upstream_script_and_native_series() {
        let source = source();
        let mut indicator = CvdIndicator::new();
        indicator.rebuild_from_source(&source);
        assert!(!indicator.native_active());
        assert!(
            indicator.native.is_empty(),
            "default runs the upstream script"
        );

        indicator.on_config_changed(&with_cvd(CvdConfig {
            style: CvdStyle::Candles,
            ..CvdConfig::default()
        }));
        indicator.rebuild_from_source(&source);
        assert!(indicator.native_active());
        let data::chart::BasisSeries::Time(values) = &indicator.native.output else {
            panic!("time-based native series expected");
        };
        assert_eq!(
            values
                .values()
                .next()
                .copied()
                .flatten()
                .map(|bar| bar.close),
            Some(4.0)
        );

        indicator.on_config_changed(&Config::default());
        indicator.rebuild_from_source(&source);
        assert!(!indicator.native_active());
        assert!(indicator.native.is_empty(), "native state is dropped again");
    }

    #[test]
    fn tooltip_lists_candle_open_close_and_change() {
        let fmt = data::util::format_with_commas;
        let text = cvd_tooltip_text(&bar(10.0, 4.0), CvdStyle::Candles, false);
        assert_eq!(
            text,
            format!(
                "CVD open: {}\nCVD close: {}\nCVD change: {}",
                fmt(10.0),
                fmt(4.0),
                fmt(-6.0)
            )
        );
        let line = cvd_tooltip_text(&bar(10.0, 4.0), CvdStyle::Line, false);
        assert_eq!(line, format!("CVD: {}", fmt(4.0)));
        let line_with_change = cvd_tooltip_text(&bar(10.0, 4.0), CvdStyle::Line, true);
        assert_eq!(
            line_with_change,
            format!("CVD: {}\nCVD change: {}", fmt(4.0), fmt(-6.0))
        );
    }
}
