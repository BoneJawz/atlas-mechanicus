use atlas_mechanicus::atlas_core::domain::{
    ActivityAssociation, AssociationId, AssociationPolicy, AssociationWindowType, DailyTimeRange,
    Weekday,
};
use atlas_mechanicus::atlas_core::storage::TaskStore;
use chrono::NaiveTime;
use eframe::egui::{self, Color32, RichText};
use std::io;

pub(super) fn ensure_defaults(store: &mut TaskStore) -> io::Result<()> {
    for name in ["Work", "Class", "Personal"] {
        if !store
            .associations()
            .iter()
            .any(|association| association.name().eq_ignore_ascii_case(name))
        {
            let association = ActivityAssociation::new(name).map_err(io::Error::other)?;
            store.insert_association(association)?;
        }
    }
    Ok(())
}

pub(super) struct AssociationPanel {
    selected: Option<AssociationId>,
    days: [bool; 7],
    kind: AssociationWindowType,
    start: String,
    end: String,
    all_day: bool,
    zone: Option<String>,
    message: Option<Result<String, String>>,
    edit: Option<WindowEdit>,
}

struct WindowEdit {
    kind: AssociationWindowType,
    day: Weekday,
    original: DailyTimeRange,
    start: String,
    end: String,
}

impl Default for AssociationPanel {
    fn default() -> Self {
        Self {
            selected: None,
            days: [true, true, true, true, true, false, false],
            kind: AssociationWindowType::HardAllowed,
            start: "09:00".into(),
            end: "17:00".into(),
            all_day: false,
            zone: None,
            message: None,
            edit: None,
        }
    }
}

impl AssociationPanel {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        store: &mut TaskStore,
        ink: Color32,
        muted: Color32,
    ) {
        ui.heading(RichText::new("Associations").size(28.0).strong().color(ink));
        ui.add_space(6.0);
        ui.label(
            RichText::new("Choose when tasks in each association can be scheduled.").color(muted),
        );
        ui.add_space(18.0);
        let current_zone = store.weekly_availability().time_zone();
        let zone = self.zone.get_or_insert_with(|| current_zone.to_string());
        let mut save_zone = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Time zone");
            ui.add(egui::TextEdit::singleline(zone).desired_width(210.0));
            save_zone = ui.button("Save time zone").clicked();
        });
        if save_zone {
            self.message = Some(match zone.trim().parse::<chrono_tz::Tz>() {
                Ok(zone) => {
                    let mut availability = store.weekly_availability().clone();
                    availability.set_time_zone(zone);
                    store
                        .set_weekly_availability(availability)
                        .map(|()| "Time zone saved.".to_owned())
                        .map_err(|error| error.to_string())
                }
                Err(_) => Err("Enter an IANA time zone, such as America/New_York.".into()),
            });
        }
        ui.label(
            RichText::new(format!(
                "All windows use {}.",
                store.weekly_availability().time_zone()
            ))
            .size(11.0)
            .color(muted),
        );
        ui.add_space(14.0);
        if self.selected.is_none() {
            self.selected = store
                .associations()
                .first()
                .map(|association| association.id());
        }
        ui.horizontal_wrapped(|ui| {
            for association in store.associations() {
                if ui
                    .selectable_label(self.selected == Some(association.id()), association.name())
                    .clicked()
                {
                    self.selected = Some(association.id());
                    self.message = None;
                    self.edit = None;
                }
            }
        });
        ui.separator();
        let Some(id) = self.selected else {
            ui.label("No associations are available.");
            return;
        };
        ui.label("Add a weekly window");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.kind,
                AssociationWindowType::HardAllowed,
                "Allowed",
            );
            ui.selectable_value(
                &mut self.kind,
                AssociationWindowType::HardForbidden,
                "Forbidden",
            );
        });
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Weekdays").clicked() {
                self.days = [true, true, true, true, true, false, false];
            }
            if ui.small_button("Weekends").clicked() {
                self.days = [false, false, false, false, false, true, true];
            }
            if ui.small_button("Every day").clicked() {
                self.days = [true; 7];
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (index, name) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                .iter()
                .enumerate()
            {
                ui.toggle_value(&mut self.days[index], *name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.all_day, |ui| {
                ui.label("From");
                ui.add(egui::TextEdit::singleline(&mut self.start).desired_width(55.0));
                ui.label("to");
                ui.add(egui::TextEdit::singleline(&mut self.end).desired_width(55.0));
            });
            ui.checkbox(&mut self.all_day, "All day");
            if ui.button("Add window").clicked() {
                let policy = store
                    .association_policy(id)
                    .cloned()
                    .unwrap_or_else(|| AssociationPolicy::new(id));
                self.message = Some(
                    build_policy(
                        policy,
                        self.kind,
                        self.days,
                        &self.start,
                        &self.end,
                        self.all_day,
                    )
                    .and_then(|policy| {
                        store
                            .set_association_policy(policy)
                            .map_err(|error| error.to_string())
                    })
                    .map(|()| "Window saved.".to_owned()),
                );
            }
        });
        ui.label(
            RichText::new(
                "Use 24-hour times (HH:MM). Overnight ranges continue into the next day.",
            )
            .size(11.0)
            .color(muted),
        );
        ui.add_space(8.0);
        if let Some(message) = &self.message {
            match message {
                Ok(message) => {
                    ui.label(RichText::new(message).color(muted));
                }
                Err(message) => {
                    ui.colored_label(Color32::from_rgb(180, 67, 60), message);
                }
            }
        }
        ui.add_space(8.0);
        let policy = store
            .association_policy(id)
            .cloned()
            .unwrap_or_else(|| AssociationPolicy::new(id));
        ui.label(
            RichText::new(if policy.has_allowed_windows() {
                "Tasks can use only the allowed windows; forbidden windows are subtracted."
            } else {
                "No allowed windows: this association is unrestricted except for forbidden windows."
            })
            .size(12.0)
            .color(muted),
        );
        ui.label(
            RichText::new("Global unavailable time and fixed events still block scheduling.")
                .size(11.0)
                .color(muted),
        );
        ui.add_space(12.0);
        let mut remove = None;
        let mut begin_edit = None;
        let mut save_edit = false;
        let mut cancel_edit = false;
        egui::ScrollArea::vertical()
            .id_salt("association_windows")
            .show(ui, |ui| {
                for (kind, label) in [
                    (AssociationWindowType::HardAllowed, "Allowed"),
                    (AssociationWindowType::HardForbidden, "Forbidden"),
                ] {
                    ui.label(RichText::new(label).strong());
                    let mut any = false;
                    for (day, name) in Weekday::ALL.into_iter().zip([
                        "Monday",
                        "Tuesday",
                        "Wednesday",
                        "Thursday",
                        "Friday",
                        "Saturday",
                        "Sunday",
                    ]) {
                        for (index, range) in policy.windows_on(kind, day).iter().enumerate() {
                            any = true;
                            ui.push_id((label, name, index), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(edit) = self.edit.as_mut().filter(|edit| {
                                        edit.kind == kind
                                            && edit.day == day
                                            && edit.original == *range
                                    }) {
                                        ui.label(name);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut edit.start)
                                                .desired_width(55.0),
                                        );
                                        ui.label("to");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut edit.end)
                                                .desired_width(55.0),
                                        );
                                        save_edit = ui.small_button("Save").clicked();
                                        cancel_edit = ui.small_button("Cancel").clicked();
                                        return;
                                    }
                                    ui.label(format!(
                                        "{name}   {} - {}",
                                        format_minute(range.start_minute()),
                                        format_minute(range.end_minute())
                                    ));
                                    if ui.small_button("Edit").clicked() {
                                        begin_edit = Some(WindowEdit {
                                            kind,
                                            day,
                                            original: *range,
                                            start: format_minute(range.start_minute()),
                                            end: format_minute(range.end_minute()),
                                        });
                                    }
                                    if ui.small_button("Remove").clicked() {
                                        remove = Some((kind, day, index));
                                    }
                                });
                            });
                        }
                    }
                    if !any {
                        ui.label(RichText::new("None").color(muted));
                    }
                    ui.add_space(10.0);
                    ui.separator();
                }
            });
        if let Some(edit) = begin_edit {
            self.edit = Some(edit);
            self.message = None;
        }
        if cancel_edit {
            self.edit = None;
        }
        if save_edit {
            if let Some(edit) = &self.edit {
                let result = replace_window(&policy, edit).and_then(|next| {
                    store
                        .set_association_policy(next)
                        .map_err(|error| error.to_string())
                });
                if result.is_ok() {
                    self.edit = None;
                }
                self.message = Some(result.map(|()| "Window updated.".to_owned()));
            }
        }
        if let Some((kind, day, index)) = remove {
            let mut next = policy;
            next.remove_window(kind, day, index);
            self.message = Some(
                store
                    .set_association_policy(next)
                    .map(|()| "Window removed.".to_owned())
                    .map_err(|error| error.to_string()),
            );
            if self.message.as_ref().is_some_and(Result::is_ok) {
                self.edit = None;
            }
        }
    }
}

fn replace_window(
    policy: &AssociationPolicy,
    edit: &WindowEdit,
) -> Result<AssociationPolicy, String> {
    let index = policy
        .windows_on(edit.kind, edit.day)
        .iter()
        .position(|range| *range == edit.original)
        .ok_or_else(|| {
            "This range has changed. Cancel and edit its current saved range.".to_owned()
        })?;
    let mut next = policy.clone();
    next.remove_window(edit.kind, edit.day, index);
    build_policy(
        next,
        edit.kind,
        Weekday::ALL.map(|day| day == edit.day),
        &edit.start,
        &edit.end,
        false,
    )
}

fn format_minute(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Validate the entire entry before committing one policy through the store.
fn build_policy(
    mut policy: AssociationPolicy,
    kind: AssociationWindowType,
    days: [bool; 7],
    start: &str,
    end: &str,
    all_day: bool,
) -> Result<AssociationPolicy, String> {
    if !days.iter().any(|selected| *selected) {
        return Err("Choose at least one day.".into());
    }
    let times = if all_day {
        None
    } else {
        let parse = |value: &str| {
            NaiveTime::parse_from_str(value.trim(), "%H:%M")
                .map_err(|_| "Enter times as HH:MM, for example 09:00 or 17:30.".to_owned())
        };
        let start = parse(start)?;
        // Daily saved ranges use 24:00 for the end of the day.
        if end.trim() == "24:00" {
            if start == NaiveTime::MIN {
                None
            } else {
                Some((start, NaiveTime::MIN))
            }
        } else {
            Some((start, parse(end)?))
        }
    };
    for (day, selected) in Weekday::ALL.into_iter().zip(days) {
        if !selected {
            continue;
        }
        if let Some((start, end)) = times {
            policy
                .add_window(kind, day, start, end)
                .map_err(|error| error.to_string())?;
        } else {
            policy.add_all_day(kind, day);
        }
    }
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_one_daily_range_preserves_other_days_and_handles_midnight() {
        let kind = AssociationWindowType::HardAllowed;
        let policy = build_policy(
            AssociationPolicy::new(AssociationId::new()),
            kind,
            [true, true, false, false, false, false, false],
            "09:00",
            "17:00",
            false,
        )
        .unwrap();
        let mut edit = WindowEdit {
            kind,
            day: Weekday::Monday,
            original: policy.windows_on(kind, Weekday::Monday)[0],
            start: "10:00".into(),
            end: "16:00".into(),
        };
        let changed = replace_window(&policy, &edit).unwrap();
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].start_minute(),
            600
        );
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].end_minute(),
            960
        );
        assert_eq!(
            changed.windows_on(kind, Weekday::Tuesday),
            policy.windows_on(kind, Weekday::Tuesday)
        );
        edit.end = "invalid".into();
        assert!(replace_window(&policy, &edit).is_err());
        assert_eq!(policy.windows_on(kind, Weekday::Monday)[0], edit.original);
        edit.start = "00:00".into();
        edit.end = "24:00".into();
        let changed = replace_window(&policy, &edit).unwrap();
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].start_minute(),
            0
        );
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].end_minute(),
            1440
        );
        edit.start = "22:00".into();
        let changed = replace_window(&policy, &edit).unwrap();
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].start_minute(),
            1320
        );
        assert_eq!(
            changed.windows_on(kind, Weekday::Monday)[0].end_minute(),
            1440
        );
        assert!(replace_window(&changed, &edit).is_err());
    }

    #[test]
    fn selected_days_and_overnight_windows_follow_core_rules() {
        let policy = build_policy(
            AssociationPolicy::new(AssociationId::new()),
            AssociationWindowType::HardAllowed,
            [false, false, false, false, false, false, true],
            "22:00",
            "02:00",
            false,
        )
        .unwrap();
        assert_eq!(
            policy.windows_on(AssociationWindowType::HardAllowed, Weekday::Sunday)[0].end_minute(),
            1440
        );
        assert_eq!(
            policy.windows_on(AssociationWindowType::HardAllowed, Weekday::Monday)[0].end_minute(),
            120
        );
        assert!(!policy.is_allowed(Weekday::Tuesday, NaiveTime::from_hms_opt(9, 0, 0).unwrap()));
        let policy = build_policy(
            policy,
            AssociationWindowType::HardForbidden,
            [true, false, false, false, false, false, false],
            "01:00",
            "02:00",
            false,
        )
        .unwrap();
        assert!(!policy.is_allowed(Weekday::Monday, NaiveTime::from_hms_opt(1, 30, 0).unwrap()));
    }

    #[test]
    fn invalid_entries_are_rejected_and_all_day_does_not_need_times() {
        let policy = AssociationPolicy::new(AssociationId::new());
        for (days, start, end) in [
            ([false; 7], "09:00", "17:00"),
            ([true; 7], "bad", "17:00"),
            ([true; 7], "09:00", "09:00"),
        ] {
            assert!(build_policy(
                policy.clone(),
                AssociationWindowType::HardAllowed,
                days,
                start,
                end,
                false
            )
            .is_err());
        }
        let policy = build_policy(
            policy,
            AssociationWindowType::HardForbidden,
            [true; 7],
            "",
            "",
            true,
        )
        .unwrap();
        assert_eq!(format_minute(1440), "24:00");
        assert!(Weekday::ALL
            .into_iter()
            .all(|day| !policy.is_allowed(day, NaiveTime::from_hms_opt(12, 0, 0).unwrap())));
    }

    #[test]
    fn default_associations_reuse_existing_names_and_task_links_persist() {
        let path =
            std::env::temp_dir().join(format!("atlas-associations-{}.json", uuid::Uuid::new_v4()));
        let mut store = TaskStore::open(&path).unwrap();
        let work = ActivityAssociation::new("work").unwrap();
        let id = work.id();
        store.insert_association(work).unwrap();
        ensure_defaults(&mut store).unwrap();
        ensure_defaults(&mut store).unwrap();
        assert_eq!(store.associations().len(), 3);
        let policy = build_policy(
            AssociationPolicy::new(id),
            AssociationWindowType::HardAllowed,
            [true, true, true, true, true, false, false],
            "09:00",
            "17:00",
            false,
        )
        .unwrap();
        store.set_association_policy(policy.clone()).unwrap();
        let mut task = atlas_mechanicus::atlas_core::domain::Task::new("Example").unwrap();
        task.set_association_id(Some(id));
        store.insert(task).unwrap();
        let restored = TaskStore::open(&path).unwrap();
        assert_eq!(restored.association_policy(id), Some(&policy));
        assert_eq!(restored.list_tasks()[0].association_id(), Some(id));
        std::fs::remove_file(path).unwrap();
    }
}
