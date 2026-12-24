use atlas_mechanicus::atlas_core::domain::TaskStatus;
use atlas_mechanicus::atlas_core::optimizer::WeeklyPlan;
use atlas_mechanicus::atlas_core::storage::TaskStore;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};

const HOUR_HEIGHT: f32 = 72.0;
const TIME_GUTTER: f32 = 54.0;
const RIGHT_GUTTER: f32 = 18.0;
const MONTH_LIMIT: usize = 3;

#[derive(Default)]
pub(super) struct Calendar {
    grid_focus: Option<(NaiveDate, usize)>,
}

struct Entry {
    title: String,
    time: EntryTime,
    hint: String,
}

enum EntryTime {
    Timed {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    Untimed,
}

fn entries_for_day(store: &TaskStore, plan: Option<&WeeklyPlan>, date: NaiveDate) -> Vec<Entry> {
    let zone = store.weekly_availability().time_zone();
    let mut entries = Vec::new();
    let active_plan = plan
        .filter(|plan| date >= plan.week_start() && date < plan.week_start() + Duration::days(7));
    let mut add_timed = |title: &str, start: DateTime<Utc>, end: DateTime<Utc>| {
        if day_segment(start, end, date, zone).is_some() {
            entries.push(Entry {
                title: title.to_owned(),
                time: EntryTime::Timed { start, end },
                hint: format!(
                    "{} - {} ({zone})",
                    start.with_timezone(&zone).format("%a %H:%M"),
                    end.with_timezone(&zone).format("%a %H:%M")
                ),
            });
        }
    };
    if let Some(plan) = active_plan {
        for task in plan.scheduled() {
            add_timed(task.title(), task.start(), task.end());
        }
        for event in plan.scheduled_flexible_events() {
            add_timed(event.title(), event.start(), event.end());
        }
    }
    for event in store.fixed_events() {
        add_timed(event.title(), event.start(), event.end());
    }
    for task in store.list_tasks().iter().filter(|task| {
        task.status() != TaskStatus::Cancelled
            && task.deadline().is_some_and(|due| due.due_date() == date)
            && !plan.is_some_and(|plan| {
                plan.scheduled()
                    .iter()
                    .any(|scheduled| scheduled.task_id() == task.id())
            })
    }) {
        entries.push(Entry {
            title: task.title().to_owned(),
            time: EntryTime::Untimed,
            hint: "Task deadline; no scheduled time".into(),
        });
    }
    if active_plan.is_none() {
        for event in store
            .flexible_events()
            .iter()
            .filter(|event| event.window_start().with_timezone(&zone).date_naive() == date)
        {
            entries.push(Entry {
                title: event.title().to_owned(),
                time: EntryTime::Untimed,
                hint: format!(
                    "Unscheduled window: {} - {} ({zone})",
                    event.window_start().with_timezone(&zone).format("%a %H:%M"),
                    event.window_end().with_timezone(&zone).format("%a %H:%M")
                ),
            });
        }
    }
    entries.sort_by_key(|entry| match entry.time {
        EntryTime::Untimed => None,
        EntryTime::Timed { start, .. } => Some(start),
    });
    entries
}

/// Split overnight intervals at local midnight, without drawing an extra day
/// for an interval that ends exactly at midnight.
fn day_segment(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    day: NaiveDate,
    zone: Tz,
) -> Option<(f32, f32)> {
    let start = start.with_timezone(&zone);
    let end = end.with_timezone(&zone);
    if start.date_naive() > day
        || end.date_naive() < day
        || (end.date_naive() == day && end.time() == chrono::NaiveTime::MIN)
    {
        return None;
    }
    let from = if start.date_naive() < day {
        0.0
    } else {
        start.time().num_seconds_from_midnight() as f32 / 60.0
    };
    let to = if end.date_naive() > day {
        1440.0
    } else {
        end.time().num_seconds_from_midnight() as f32 / 60.0
    };
    Some((from, to.max(from + 1.0).min(1440.0)))
}

/// Assign overlapping intervals separate lanes within their shared time group.
fn lanes(segments: &[(f32, f32)]) -> Vec<(usize, usize)> {
    let mut result = vec![(0, 1); segments.len()];
    let mut group: Vec<usize> = Vec::new();
    let mut lane_ends: Vec<f32> = Vec::new();
    let mut group_end = 0.0_f32;
    for (index, &(start, end)) in segments.iter().enumerate() {
        if start >= group_end {
            for index in group.drain(..) {
                result[index].1 = lane_ends.len();
            }
            lane_ends.clear();
        }
        let lane = lane_ends
            .iter()
            .position(|end| *end <= start)
            .unwrap_or(lane_ends.len());
        if lane == lane_ends.len() {
            lane_ends.push(end);
        } else {
            lane_ends[lane] = end;
        }
        result[index].0 = lane;
        group.push(index);
        group_end = if group.len() == 1 {
            end
        } else {
            group_end.max(end)
        };
    }
    for index in group {
        result[index].1 = lane_ends.len();
    }
    result
}

impl Calendar {
    pub(super) fn time_grid(
        &mut self,
        ui: &mut Ui,
        store: &TaskStore,
        plan: Option<&WeeklyPlan>,
        start: NaiveDate,
        days: usize,
        (accent, muted): (Color32, Color32),
    ) {
        let zone = store.weekly_availability().time_zone();
        let today = Utc::now().with_timezone(&zone).date_naive();
        let entries: Vec<_> = (0..days)
            .map(|offset| entries_for_day(store, plan, start + Duration::days(offset as i64)))
            .collect();
        let width = ui.available_width();
        let column = ((width - TIME_GUTTER - RIGHT_GUTTER) / days as f32).max(1.0);
        // Header and untimed entries stay above the scrolling hour grid.
        let (header, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
        for offset in 0..days {
            let date = start + Duration::days(offset as i64);
            ui.painter().text(
                egui::pos2(
                    header.left() + TIME_GUTTER + column * (offset as f32 + 0.5),
                    header.center().y,
                ),
                Align2::CENTER_CENTER,
                date.format("%a %-d").to_string(),
                FontId::proportional(12.0),
                if date == today { accent } else { muted },
            );
        }
        let untimed_count = entries
            .iter()
            .map(|entries| {
                entries
                    .iter()
                    .filter(|entry| matches!(entry.time, EntryTime::Untimed))
                    .count()
            })
            .max()
            .unwrap_or(0);
        if untimed_count > 0 {
            // Limit this strip's height as well; all items remain scrollable.
            egui::ScrollArea::vertical()
                .id_salt("untimed_calendar")
                .max_height(92.0)
                .show(ui, |ui| {
                    let (strip, _) = ui.allocate_exact_size(
                        egui::vec2(width, untimed_count as f32 * 20.0 + 6.0),
                        Sense::hover(),
                    );
                    ui.painter().text(
                        strip.left_top() + egui::vec2(0.0, 4.0),
                        Align2::LEFT_TOP,
                        "No time",
                        FontId::proportional(10.0),
                        muted,
                    );
                    for (day, entries) in entries.iter().enumerate() {
                        for (row, entry) in entries
                            .iter()
                            .filter(|entry| matches!(entry.time, EntryTime::Untimed))
                            .enumerate()
                        {
                            let rect = Rect::from_min_size(
                                strip.left_top()
                                    + egui::vec2(
                                        TIME_GUTTER + column * day as f32 + 3.0,
                                        row as f32 * 20.0 + 3.0,
                                    ),
                                egui::vec2((column - 6.0).max(1.0), 18.0),
                            );
                            title_in_rect(ui, rect, entry, accent, ("untimed", day, row));
                        }
                    }
                });
        }
        ui.separator();
        ui.style_mut().spacing.scroll.floating = true;
        ui.style_mut().spacing.scroll.floating_allocated_width = 0.0;
        let focus = (start, days);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("hour_grid", days))
            .auto_shrink([false, false]);
        if self.grid_focus != Some(focus) {
            scroll = scroll.vertical_scroll_offset(8.0 * HOUR_HEIGHT);
            self.grid_focus = Some(focus);
        }
        scroll.show(ui, |ui| {
            let (grid, _) = ui
                .allocate_exact_size(egui::vec2(width, HOUR_HEIGHT * 24.0 + 12.0), Sense::hover());
            let left = grid.left() + TIME_GUTTER;
            let right = left + column * days as f32;
            let line = Color32::from_rgb(225, 229, 235);
            for hour in 0..=24 {
                let y = grid.top() + hour as f32 * HOUR_HEIGHT;
                ui.painter().line_segment(
                    [egui::pos2(left, y), egui::pos2(right, y)],
                    Stroke::new(1.0_f32, line),
                );
                ui.painter().text(
                    egui::pos2(left - 8.0, y + 2.0),
                    Align2::RIGHT_TOP,
                    format!("{hour:02}:00"),
                    FontId::proportional(11.0),
                    muted,
                );
                if hour < 24 {
                    let half = y + HOUR_HEIGHT * 0.5;
                    ui.painter().line_segment(
                        [egui::pos2(left, half), egui::pos2(right, half)],
                        Stroke::new(0.5_f32, line),
                    );
                }
            }
            for day in 0..=days {
                let x = left + day as f32 * column;
                ui.painter().line_segment(
                    [
                        egui::pos2(x, grid.top()),
                        egui::pos2(x, grid.top() + 24.0 * HOUR_HEIGHT),
                    ],
                    Stroke::new(1.0_f32, line),
                );
            }
            for (day, entries) in entries.iter().enumerate() {
                let date = start + Duration::days(day as i64);
                let mut timed: Vec<_> = entries
                    .iter()
                    .filter_map(|entry| match entry.time {
                        EntryTime::Timed { start, end } => {
                            day_segment(start, end, date, zone).map(|segment| (entry, segment))
                        }
                        EntryTime::Untimed => None,
                    })
                    .collect();
                timed.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
                let segments: Vec<_> = timed.iter().map(|(_, segment)| *segment).collect();
                for (index, ((entry, (from, to)), (lane, lane_count))) in
                    timed.iter().zip(lanes(&segments)).enumerate()
                {
                    let lane_width = column / lane_count as f32;
                    let rect = Rect::from_min_size(
                        egui::pos2(
                            left + column * day as f32 + lane_width * lane as f32 + 2.0,
                            grid.top() + from / 60.0 * HOUR_HEIGHT + 1.0,
                        ),
                        egui::vec2(
                            (lane_width - 4.0).max(1.0),
                            ((to - from) / 60.0 * HOUR_HEIGHT - 2.0).max(2.0),
                        ),
                    );
                    ui.painter()
                        .rect_filled(rect, 3.0, Color32::from_rgb(232, 238, 252));
                    ui.painter().line_segment(
                        [rect.left_top(), rect.left_bottom()],
                        Stroke::new(2.0_f32, accent),
                    );
                    title_in_rect(
                        ui,
                        rect.shrink2(egui::vec2(4.0, 3.0)),
                        entry,
                        accent,
                        ("timed", day, index),
                    );
                }
            }
        });
    }

    pub(super) fn month(
        &self,
        ui: &mut Ui,
        store: &TaskStore,
        plan: Option<&WeeklyPlan>,
        date: NaiveDate,
        accent: Color32,
        muted: Color32,
    ) -> Option<NaiveDate> {
        let first = date.with_day(1).unwrap_or(date);
        let start = first - Duration::days(first.weekday().num_days_from_monday() as i64);
        let today = Utc::now()
            .with_timezone(&store.weekly_availability().time_zone())
            .date_naive();
        let width = ui.available_width();
        let column = width / 7.0;
        let cell_height = 116.0;
        let mut open_day = None;
        let (header, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
        for (day, name) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .enumerate()
        {
            ui.painter().text(
                header.left_top() + egui::vec2(column * day as f32 + 6.0, 2.0),
                Align2::LEFT_TOP,
                name,
                FontId::proportional(11.0),
                muted,
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("month_cells")
            .show(ui, |ui| {
                for week in 0..6 {
                    let (row, _) =
                        ui.allocate_exact_size(egui::vec2(width, cell_height), Sense::hover());
                    for day in 0..7 {
                        let date = start + Duration::days((week * 7 + day) as i64);
                        let cell = Rect::from_min_size(
                            row.left_top() + egui::vec2(column * day as f32, 0.0),
                            egui::vec2(column, cell_height),
                        );
                        let label = Rect::from_min_size(
                            cell.left_top() + egui::vec2(5.0, 2.0),
                            egui::vec2((column - 10.0).max(1.0), 20.0),
                        );
                        let color = if date == today {
                            accent
                        } else if date.month() == first.month() {
                            ui.visuals().text_color()
                        } else {
                            muted
                        };
                        ui.painter().text(
                            label.left_center(),
                            Align2::LEFT_CENTER,
                            date.day().to_string(),
                            FontId::proportional(12.0),
                            color,
                        );
                        if ui
                            .interact(label, ui.id().with(("month_day", date)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            open_day = Some(date);
                        }
                        let entries = entries_for_day(store, plan, date);
                        for (index, entry) in entries.iter().take(MONTH_LIMIT).enumerate() {
                            let rect = Rect::from_min_size(
                                cell.left_top() + egui::vec2(6.0, 26.0 + index as f32 * 20.0),
                                egui::vec2((column - 12.0).max(1.0), 18.0),
                            );
                            title_in_rect(
                                ui,
                                rect,
                                entry,
                                accent,
                                ("month", week * 7 + day, index),
                            );
                        }
                        let hidden = entries.len().saturating_sub(MONTH_LIMIT);
                        if hidden > 0 {
                            let rect = Rect::from_min_size(
                                cell.left_top() + egui::vec2(6.0, 87.0),
                                egui::vec2((column - 12.0).max(1.0), 21.0),
                            );
                            let response = ui
                                .interact(rect, ui.id().with(("month_more", date)), Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().text(
                                rect.left_center(),
                                Align2::LEFT_CENTER,
                                format!("+{hidden} tasks"),
                                FontId::proportional(11.0),
                                if response.hovered() { accent } else { muted },
                            );
                            if response.clicked() {
                                open_day = Some(date);
                            }
                        }
                        ui.painter().line_segment(
                            [cell.left_bottom(), cell.right_bottom()],
                            Stroke::new(1.0_f32, Color32::from_rgb(225, 229, 235)),
                        );
                    }
                }
            });
        open_day
    }
}

fn title_in_rect(ui: &mut Ui, rect: Rect, entry: &Entry, color: Color32, id: (&str, usize, usize)) {
    let rect = Rect::from_min_max(
        rect.min,
        egui::pos2(
            rect.max.x.max(rect.min.x + 1.0),
            rect.max.y.max(rect.min.y + 1.0),
        ),
    );
    let mut job = egui::text::LayoutJob::simple(
        entry.title.clone(),
        FontId::proportional(11.0),
        color,
        rect.width(),
    );
    job.wrap.max_rows = (rect.height() / 13.0).floor().max(1.0) as usize;
    job.wrap.break_anywhere = false;
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(rect.left_top(), galley, color);
    ui.interact(rect, ui.id().with(id), Sense::hover())
        .on_hover_text(format!("{}\n{}", entry.title, entry.hint));
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn overnight_events_split_on_local_dates_without_midnight_duplicate() {
        let zone = chrono_tz::America::New_York;
        let date = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let start = zone
            .with_ymd_and_hms(2026, 12, 21, 23, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let midnight = zone
            .with_ymd_and_hms(2026, 12, 22, 0, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            day_segment(start, midnight, date, zone),
            Some((1380.0, 1440.0))
        );
        assert_eq!(
            day_segment(start, midnight, date + Duration::days(1), zone),
            None
        );
        let end = midnight + Duration::minutes(30);
        assert_eq!(
            day_segment(start, end, date + Duration::days(1), zone),
            Some((0.0, 30.0))
        );
        assert_eq!(
            day_segment(start, end, date - Duration::days(1), zone),
            None
        );
    }

    #[test]
    fn overlapping_events_get_lanes_but_adjacent_tasks_use_full_width() {
        let assigned = lanes(&[
            (540.0, 600.0),
            (570.0, 660.0),
            (600.0, 630.0),
            (660.0, 690.0),
            (690.0, 720.0),
        ]);
        assert_eq!(assigned, vec![(0, 2), (1, 2), (0, 2), (0, 1), (0, 1)]);
        assert!(lanes(&[]).is_empty());
    }

    #[test]
    fn deadlines_stay_untimed_until_scheduled_and_are_not_duplicated() {
        use atlas_mechanicus::atlas_core::domain::{
            Deadline, DeadlineKind, Task, WeeklyAvailability,
        };
        use atlas_mechanicus::atlas_core::optimizer::WeeklyOptimizer;
        let path =
            std::env::temp_dir().join(format!("atlas-calendar-{}.json", uuid::Uuid::new_v4()));
        let mut store = TaskStore::open(&path).unwrap();
        store
            .set_weekly_availability(WeeklyAvailability::new(chrono_tz::UTC))
            .unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let mut task = Task::new("Due task").unwrap();
        task.set_deadline(Some(Deadline::new(date, DeadlineKind::Hard)));
        task.set_estimated_duration(Some(std::time::Duration::from_secs(1800)))
            .unwrap();
        store.insert(task).unwrap();
        let before = entries_for_day(&store, None, date);
        assert_eq!(before.len(), 1);
        assert!(matches!(before[0].time, EntryTime::Untimed));
        let plan = WeeklyOptimizer
            .optimize(store.list_tasks(), store.weekly_availability(), date)
            .unwrap();
        let after = entries_for_day(&store, Some(&plan), date);
        assert_eq!(after.len(), 1);
        assert!(matches!(after[0].time, EntryTime::Timed { .. }));
        std::fs::remove_file(path).unwrap();
    }
}
