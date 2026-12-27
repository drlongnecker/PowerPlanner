use crate::config::{ALL_RETAINED_MINUTES, REPORT_WINDOWS};
use crate::types::{AppState, CpuHistoryPoint};
use chrono::{DateTime, Duration, Local};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Mutex};

const LIVE_MINUTES: u64 = 120;
const GAP_MS: i64 = 60_000;

#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Usage,
    PlanTime,
    Power,
}

#[derive(Clone)]
pub(crate) enum View {
    Loading,
    Ready(History),
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct History {
    points: Arc<Vec<CpuHistoryPoint>>,
    start: usize,
    pub from: DateTime<Local>,
    pub to: DateTime<Local>,
    summary: Arc<Summary>,
    geometry: Arc<Mutex<[Option<CachedSeries>; 3]>>,
}

impl History {
    pub(crate) fn new(
        points: Arc<Vec<CpuHistoryPoint>>,
        start: usize,
        from: DateTime<Local>,
        to: DateTime<Local>,
    ) -> Self {
        Self {
            summary: Arc::new(Summary::new(&points[start..])),
            geometry: Arc::default(),
            points,
            start,
            from,
            to,
        }
    }

    pub(crate) fn plan_time(&self) -> &[PlanTimeSlice] {
        &self.summary.plan_time
    }

    pub(crate) fn energy_summary(&self) -> Option<&PowerUsageSummary> {
        self.summary.power.as_ref()
    }

    pub(crate) fn latest_energy(&self) -> Option<&CpuHistoryPoint> {
        self.summary
            .power_indices
            .last()
            .map(|&index| &self.points()[index])
    }

    pub(crate) fn x_fraction(&self, ts: DateTime<Local>) -> f32 {
        (self.fraction_millis(ts) as f64 / self.span_millis() as f64) as f32
    }

    fn fraction_millis(&self, ts: DateTime<Local>) -> i64 {
        (ts - self.from)
            .num_milliseconds()
            .clamp(0, self.span_millis())
    }

    fn span_millis(&self) -> i64 {
        (self.to - self.from).num_milliseconds().max(1)
    }

    pub(crate) fn hover(&self, fraction: f32, series: Series) -> Option<&CpuHistoryPoint> {
        let target = self.from
            + Duration::milliseconds(
                (f64::from(fraction.clamp(0.0, 1.0)) * self.span_millis() as f64).round() as i64,
            );
        let points = self.points();
        let (left, right) = if matches!(series, Series::Cpu) {
            let right = points.partition_point(|point| point.ts < target);
            (
                right.checked_sub(1).and_then(|left| points.get(left)),
                points.get(right),
            )
        } else {
            let indices = &self.summary.power_indices;
            let right = indices.partition_point(|&i| points[i].ts < target);
            let left = right.checked_sub(1).map(|left| &points[indices[left]]);
            (left, indices.get(right).map(|&i| &points[i]))
        };
        match (left, right) {
            (Some(left), Some(right)) if target - left.ts <= right.ts - target => Some(left),
            (_, right @ Some(_)) => right,
            (left, None) => left,
        }
    }

    pub(crate) fn series(&self, series: Series, columns: usize) -> Arc<Vec<PlotPoint>> {
        let columns = columns.max(1);
        let mut caches = self.geometry.lock().unwrap();
        let cache = &mut caches[series as usize];
        if let Some(cached) = cache.as_ref().filter(|cached| cached.columns == columns) {
            return Arc::clone(&cached.points);
        }
        let reduced = Arc::new(self.reduce(series, columns));
        *cache = Some(CachedSeries {
            columns,
            points: Arc::clone(&reduced),
        });
        reduced
    }

    fn reduce(&self, series: Series, columns: usize) -> Vec<PlotPoint> {
        let mut output = Vec::with_capacity(self.points().len().min(columns.saturating_mul(4)));
        let mut bucket: Option<(usize, [PlotPoint; 4])> = None;
        let mut previous: Option<DateTime<Local>> = None;
        let mut segment = 0;
        let span = self.span_millis() as f64;
        for (index, point) in self.points().iter().enumerate() {
            let Some(value) = series.value(point) else {
                previous = None;
                continue;
            };
            if previous.is_none_or(|ts| (point.ts - ts).num_milliseconds() > GAP_MS) {
                segment += 1;
            }
            previous = Some(point.ts);
            let sample = PlotPoint {
                index,
                segment,
                value,
            };
            let column = ((self.fraction_millis(point.ts) as f64 / span * columns as f64) as usize)
                .min(columns - 1);
            if let Some((_, mut points)) = bucket.take_if(|(current, _)| *current != column) {
                flush_column(&mut output, &mut points);
            }
            let (_, [_, minimum, maximum, last]) = bucket.get_or_insert((column, [sample; 4]));
            if value < minimum.value {
                *minimum = sample;
            }
            if value > maximum.value {
                *maximum = sample;
            }
            *last = sample;
        }
        if let Some((_, mut points)) = bucket {
            flush_column(&mut output, &mut points);
        }
        output
    }

    pub(crate) fn draw_series(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        series: Series,
        y: impl Fn(f64) -> f32,
        stroke: egui::Stroke,
    ) {
        let columns = (rect.width() * painter.ctx().pixels_per_point()).ceil() as usize;
        let samples = self.series(series, columns);
        let position = |sample: &PlotPoint| {
            let x = rect.left() + rect.width() * self.x_fraction(self.points()[sample.index].ts);
            egui::pos2(x, y(sample.value))
        };
        for run in samples.chunk_by(|left, right| left.segment == right.segment) {
            if let [sample] = run {
                painter.circle_filled(position(sample), stroke.width.max(1.5), stroke.color);
            } else {
                painter.add(egui::Shape::line(
                    run.iter().map(position).collect(),
                    stroke,
                ));
            }
        }
    }

    pub(crate) fn points(&self) -> &[CpuHistoryPoint] {
        &self.points[self.start..]
    }

    pub(crate) fn coverage(&self, ui: &mut egui::Ui) {
        let points = self.points();
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            ui.label(
                egui::RichText::new(format!(
                    "{} samples · {} covered · {} to {}",
                    points.len(),
                    coverage_duration(self.summary.covered_seconds),
                    first.ts.format("%Y-%m-%d %H:%M"),
                    last.ts.format("%Y-%m-%d %H:%M"),
                ))
                .size(super::design::type_size::HELP)
                .color(super::design::muted_text(ui.visuals())),
            );
        }
    }
}

impl View {
    pub(crate) fn show(&self, ui: &mut egui::Ui, render: impl FnOnce(&mut egui::Ui, &History)) {
        match self {
            Self::Loading => {
                ui.spinner();
                ui.label("Loading history…");
            }
            Self::Failed(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            Self::Ready(history) if history.points().is_empty() => {
                ui.weak("No samples recorded in this range.");
            }
            Self::Ready(history) => render(ui, history),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    minutes: u64,
    revision: u64,
}

type Reply = (Slot, Key, View);
type Request = (Slot, Key);

struct Entry {
    key: Key,
    view: View,
}

#[derive(Default)]
pub(crate) struct Reports {
    live: Option<Arc<VecDeque<CpuHistoryPoint>>>,
    revision: u64,
    entries: [Option<Entry>; 3],
    worker: Option<(mpsc::Sender<Request>, mpsc::Receiver<Reply>)>,
}

impl Reports {
    pub(crate) fn view(
        &mut self,
        slot: Slot,
        minutes: u64,
        state: &AppState,
        ctx: &egui::Context,
    ) -> View {
        if !self
            .live
            .as_ref()
            .is_some_and(|live| Arc::ptr_eq(live, &state.cpu_history))
        {
            self.revision += 1;
            self.live = Some(Arc::clone(&state.cpu_history));
        }
        let key = Key {
            minutes,
            revision: self.revision,
        };
        let index = slot as usize;
        if !self.entries[index]
            .as_ref()
            .is_some_and(|entry| entry.key == key)
        {
            let now = Local::now();
            let from = cutoff(now, minutes);
            let view = if minutes <= LIVE_MINUTES {
                let mut points: Vec<_> = state
                    .cpu_history
                    .iter()
                    .filter(|point| point.ts >= from)
                    .cloned()
                    .collect();
                points.sort_by_key(|point| point.ts);
                View::Ready(History::new(Arc::new(points), 0, from, now))
            } else {
                let (tx, _) = self.worker.get_or_insert_with(|| spawn_worker(ctx.clone()));
                if tx.send((slot, key)).is_ok() {
                    self.entries[index]
                        .take()
                        .filter(|entry| entry.key.minutes == minutes)
                        .map_or(View::Loading, |entry| entry.view)
                } else {
                    View::Failed(
                        "History reader stopped. Restart PowerPlanner to reconnect.".into(),
                    )
                }
            };
            self.entries[index] = Some(Entry { key, view });
        }
        if let Some((_, rx)) = &self.worker {
            for (slot, key, view) in rx.try_iter() {
                apply_reply(&mut self.entries[slot as usize], key, view);
            }
        }
        self.entries[index].as_ref().unwrap().view.clone()
    }
}

fn apply_reply(entry: &mut Option<Entry>, key: Key, view: View) {
    if let Some(entry) = entry.as_mut().filter(|entry| entry.key == key) {
        entry.view = view;
    }
}

fn spawn_worker(ctx: egui::Context) -> (mpsc::Sender<Request>, mpsc::Receiver<Reply>) {
    let (tx, requests) = mpsc::channel();
    let (replies, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut store = StoredHistory::default();
        let mut conn = None;
        while let Ok((slot, key)) = requests.recv() {
            let outcome = (|| {
                if conn.is_none() {
                    conn = Some(crate::db::open_report()?);
                }
                store.load(conn.as_ref().unwrap(), key, Local::now())
            })();
            let view = outcome.map_or_else(
                |err| View::Failed(format!("Could not read sample history: {err}")),
                View::Ready,
            );
            if replies.send((slot, key, view)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, rx)
}

#[derive(Default)]
struct StoredHistory {
    points: Arc<Vec<CpuHistoryPoint>>,
    oldest_bound: Option<i64>,
    cursor: Option<(i64, i64)>,
    revision: Option<u64>,
    widest: u64,
}

impl StoredHistory {
    fn load(
        &mut self,
        conn: &rusqlite::Connection,
        key: Key,
        now: DateTime<Local>,
    ) -> anyhow::Result<History> {
        self.widest = self.widest.max(key.minutes);
        let from = cutoff(now, key.minutes);
        let lower = cutoff(now, self.widest).timestamp_millis();
        let oldest = self.oldest_bound.unwrap_or(lower);
        let prefix = if self.oldest_bound.is_some() && lower < oldest {
            crate::db::query_report_samples(conn, lower, oldest, None)?
        } else {
            Vec::new()
        };
        let tail = if self.revision == Some(key.revision) {
            Vec::new()
        } else {
            crate::db::query_report_samples(conn, lower.max(oldest), i64::MAX, self.cursor)?
        };
        if let Some((id, last)) = tail.last().or_else(|| {
            if self.cursor.is_none() {
                prefix.last()
            } else {
                None
            }
        }) {
            self.cursor = Some((last.ts.timestamp_millis(), *id));
        }
        let expired = self
            .points
            .partition_point(|point| point.ts.timestamp_millis() < lower);
        if !prefix.is_empty() {
            self.points = Arc::new(
                prefix
                    .into_iter()
                    .map(|(_, point)| point)
                    .chain(self.points[expired..].iter().cloned())
                    .chain(tail.into_iter().map(|(_, point)| point))
                    .collect(),
            );
        } else if expired > 0 || !tail.is_empty() {
            let points = Arc::make_mut(&mut self.points);
            points.drain(..expired);
            points.extend(tail.into_iter().map(|(_, point)| point));
        }
        self.oldest_bound = Some(lower);
        self.revision = Some(key.revision);
        let start = self.points.partition_point(|point| point.ts < from);
        Ok(History::new(Arc::clone(&self.points), start, from, now))
    }
}

fn cutoff(now: DateTime<Local>, minutes: u64) -> DateTime<Local> {
    now - Duration::minutes(minutes.min(ALL_RETAINED_MINUTES).cast_signed())
}

pub(crate) fn contiguous_seconds(left: &CpuHistoryPoint, right: &CpuHistoryPoint) -> f32 {
    let millis = (right.ts - left.ts).num_milliseconds();
    if (1..=GAP_MS).contains(&millis) {
        millis as f32 / 1000.0
    } else {
        0.0
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Series {
    Cpu,
    Watts,
    Baseline,
}

impl Series {
    fn value(self, point: &CpuHistoryPoint) -> Option<f64> {
        let value = match self {
            Self::Cpu => f64::from(point.average_percent),
            Self::Watts => point.energy?.estimated_watts,
            Self::Baseline => point.energy?.baseline_watts,
        };
        value.is_finite().then_some(value)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PlotPoint {
    pub index: usize,
    pub segment: usize,
    pub value: f64,
}

struct CachedSeries {
    columns: usize,
    points: Arc<Vec<PlotPoint>>,
}

fn flush_column(output: &mut Vec<PlotPoint>, ordered: &mut [PlotPoint; 4]) {
    ordered.sort_unstable_by_key(|point| point.index);
    for &point in &*ordered {
        if output.last().is_none_or(|last| last.index != point.index) {
            output.push(point);
        }
    }
}

pub(crate) struct PlanTimeSlice {
    pub name: String,
    pub color: egui::Color32,
    pub seconds: f32,
}

pub(crate) struct PowerUsageSummary {
    pub sample_count: usize,
    pub latest_watts: f64,
    pub average_watts: f64,
    pub peak_watts: f64,
    pub peak_baseline_watts: f64,
    pub estimated_kwh: f64,
    pub estimated_cost_usd: f64,
    pub estimated_savings_usd: f64,
}

struct Summary {
    plan_time: Vec<PlanTimeSlice>,
    covered_seconds: f64,
    power_indices: Vec<usize>,
    power: Option<PowerUsageSummary>,
}

impl Summary {
    fn new(points: &[CpuHistoryPoint]) -> Self {
        let mut plan_time = std::collections::BTreeMap::new();
        let mut covered_seconds = 0.0;
        for pair in points.windows(2) {
            let seconds = f64::from(contiguous_seconds(&pair[0], &pair[1]));
            if seconds > 0.0 {
                covered_seconds += seconds;
                *plan_time
                    .entry((&pair[0].plan_name, pair[0].plan_kind.storage_value()))
                    .or_insert(0.0) += seconds;
            }
        }
        let mut plan_time: Vec<_> = plan_time
            .into_iter()
            .map(|((name, kind), seconds)| PlanTimeSlice {
                name: name.clone(),
                color: crate::types::CpuHistoryPlanKind::from_storage(kind).color(),
                seconds: seconds as f32,
            })
            .collect();
        plan_time.sort_by(|left, right| right.seconds.total_cmp(&left.seconds));

        let mut power_indices = Vec::new();
        let mut total_watts = 0.0;
        let mut power = PowerUsageSummary {
            sample_count: 0,
            latest_watts: 0.0,
            average_watts: 0.0,
            peak_watts: 0.0,
            peak_baseline_watts: 0.0,
            estimated_kwh: 0.0,
            estimated_cost_usd: 0.0,
            estimated_savings_usd: 0.0,
        };
        for (index, point) in points.iter().enumerate() {
            if let Some(energy) = point.energy {
                power_indices.push(index);
                total_watts += energy.estimated_watts;
                power.latest_watts = energy.estimated_watts;
                power.peak_watts = power.peak_watts.max(energy.estimated_watts);
                power.peak_baseline_watts = power.peak_baseline_watts.max(energy.baseline_watts);
                power.estimated_kwh += energy.estimated_kwh;
                power.estimated_cost_usd += energy.estimated_cost_usd;
                power.estimated_savings_usd += energy.estimated_savings_usd;
            }
        }
        power.sample_count = power_indices.len();
        let power = (power.sample_count > 0).then(|| {
            power.average_watts = total_watts / power.sample_count as f64;
            power
        });
        Self {
            plan_time,
            covered_seconds,
            power_indices,
            power,
        }
    }
}

#[cfg(test)]
pub(crate) fn summarize_plan_time(points: &[CpuHistoryPoint]) -> Vec<PlanTimeSlice> {
    Summary::new(points).plan_time
}

#[cfg(test)]
pub(crate) fn summarize_power(points: &[CpuHistoryPoint]) -> Option<PowerUsageSummary> {
    Summary::new(points).power
}

fn coverage_duration(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        3600..=86399 => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}d {}h", seconds / 86400, seconds / 3600 % 24),
    }
}

pub(crate) fn window_label(minutes: u64) -> String {
    if minutes >= 1440 {
        format!("{} days", minutes / 1440)
    } else {
        format!("{minutes} min")
    }
}

pub(crate) fn window_selector(ui: &mut egui::Ui, id: &str, minutes: &mut u64, changed: &mut bool) {
    egui::ComboBox::from_id_source(id)
        .selected_text(window_label(*minutes))
        .width(100.0)
        .show_ui(ui, |ui| {
            for value in REPORT_WINDOWS {
                *changed |= ui
                    .selectable_value(minutes, value, window_label(value))
                    .changed();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_series_keeps_spike_gap_endpoints_and_raw_hover() {
        use crate::types::{CpuHistoryEnergyEstimate, CpuHistoryPlanKind};
        let from = Local::now();
        let paused_at = 100_000;
        let points: Vec<_> = (0..259_200)
            .map(|index| CpuHistoryPoint {
                ts: from + Duration::seconds(index * 30 + if index >= paused_at { 120 } else { 0 }),
                average_percent: if index == 154_321 { 100.0 } else { 1.0 },
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Standard".into(),
                trigger: String::new(),
                energy: (index != paused_at).then_some(CpuHistoryEnergyEstimate {
                    estimated_watts: if index == 154_321 { 100.0 } else { 20.0 },
                    estimated_kwh: 0.000_976_562_5,
                    estimated_cost_usd: 0.000_488_281_25,
                    baseline_watts: if index == 154_335 { 150.0 } else { 50.0 },
                    baseline_cost_usd: 0.000_732_421_875,
                    estimated_savings_usd: 0.000_244_140_625,
                }),
            })
            .collect();
        let sample = points[paused_at as usize + 500].ts;
        let to = points.last().unwrap().ts;
        let history = History::new(Arc::new(points), 0, from, to);
        let reduced = history.series(Series::Cpu, 1200);
        assert!(reduced.len() <= 4800);
        assert_eq!(reduced.first().unwrap().index, 0);
        assert_eq!(reduced.last().unwrap().index, 259_199);
        assert_eq!(
            reduced
                .iter()
                .find(|point| point.index == 154_321)
                .unwrap()
                .value,
            100.0
        );
        assert!(reduced
            .windows(2)
            .any(|pair| pair[0].segment != pair[1].segment));
        assert!(!reduced
            .iter()
            .any(|point| history.points()[point.index].ts == sample));
        assert_eq!(
            history
                .hover(history.x_fraction(sample), Series::Cpu)
                .unwrap()
                .ts,
            sample
        );
        assert!((history.plan_time()[0].seconds - 259_198.0 * 30.0).abs() < f32::EPSILON);
        let watts = history.series(Series::Watts, 1200);
        let baseline = history.series(Series::Baseline, 1200);
        assert!(watts.len() <= 4800 && baseline.len() <= 4800);
        assert!(watts.iter().any(|point| point.index == 154_321));
        assert!(baseline.iter().any(|point| point.index == 154_335));
        let summary = history.energy_summary().unwrap();
        assert_eq!(summary.sample_count, 259_199);
        assert!((summary.estimated_kwh - 259_199.0 / 1024.0).abs() < f64::EPSILON);
        assert!((summary.estimated_cost_usd - 259_199.0 / 2048.0).abs() < f64::EPSILON);
        assert!((summary.estimated_savings_usd - 259_199.0 / 4096.0).abs() < f64::EPSILON);
        let plotted_kwh: f64 = watts
            .iter()
            .map(|point| history.points()[point.index].energy.unwrap().estimated_kwh)
            .sum();
        assert!(plotted_kwh < summary.estimated_kwh);
        assert!(Arc::ptr_eq(&reduced, &history.series(Series::Cpu, 1200)));
    }

    #[test]
    fn stable_long_range_does_not_requery_or_take_a_stale_reply() {
        let (requests, query) = mpsc::channel();
        let (reply, replies) = mpsc::channel();
        let mut reports = Reports {
            worker: Some((requests, replies)),
            ..Reports::default()
        };
        let state = AppState::default();
        let ctx = egui::Context::default();
        let _ = reports.view(Slot::Usage, 1440, &state, &ctx);
        let (slot, old) = query.try_recv().unwrap();
        let latest = ALL_RETAINED_MINUTES;
        let _ = reports.view(Slot::Usage, latest, &state, &ctx);
        let (_, selected) = query.try_recv().unwrap();
        reply.send((slot, old, View::Failed("old".into()))).unwrap();
        assert!(matches!(
            reports.view(slot, latest, &state, &ctx),
            View::Loading
        ));
        assert!(matches!(query.try_recv(), Err(mpsc::TryRecvError::Empty)));
        reply
            .send((slot, selected, View::Failed("current".into())))
            .unwrap();
        assert!(
            matches!(reports.view(slot, latest, &state, &ctx), View::Failed(message) if message == "current")
        );
    }
}
