use atlas_mechanicus::atlas_core::domain::{
    AssociationId, CommitmentLevel, Deadline, DeadlineKind, ProjectId, Task, TaskId, TaskStatus,
};
use atlas_mechanicus::atlas_core::storage::TaskStore;
use chrono::{Datelike, Duration as DateDuration, NaiveDate};
use eframe::egui::{self, Color32, RichText, Stroke};
use std::time::Duration;

#[path = "gui/associations.rs"]
mod associations;
#[path = "gui/calendar.rs"]
mod calendar;
#[path = "gui/planning.rs"]
mod planning;
#[path = "gui/projects.rs"]
mod projects;
#[path = "gui/task_row.rs"]
mod task_row;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([760.0, 540.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Atlas Mechanicus",
        options,
        Box::new(|_| Ok(Box::new(AtlasApp::default()))),
    )
}

struct AtlasApp {
    store: Option<TaskStore>,
    view: View,
    draft: String,
    message: Option<String>,
    calendar_date: NaiveDate,
    calendar_range: CalendarRange,
    properties: DisplayProperties,
    edit_draft: Option<EditDraft>,
    associations: associations::AssociationPanel,
    planning: planning::PlanningState,
    calendar: calendar::Calendar,
    projects: projects::ProjectPanel,
}

#[derive(Default)]
struct DisplayProperties {
    description: bool,
    deadline: bool,
    estimate: bool,
    importance: bool,
    status: bool,
    association: bool,
    project: bool,
}

struct EditDraft {
    id: TaskId,
    title: String,
    description: String,
    deadline: String,
    deadline_kind: DeadlineKind,
    estimate_hours: String,
    importance: String,
    status: TaskStatus,
    commitment: CommitmentLevel,
    association_id: Option<AssociationId>,
    project_id: Option<ProjectId>,
}

impl EditDraft {
    fn from_task(task: &Task) -> Self {
        Self {
            id: task.id(),
            title: task.title().to_owned(),
            description: task.description().unwrap_or_default().to_owned(),
            deadline: task
                .deadline()
                .map(|d| d.due_date().to_string())
                .unwrap_or_default(),
            deadline_kind: task.deadline().map_or(DeadlineKind::Hard, |d| d.kind()),
            estimate_hours: task
                .estimated_duration()
                .map(|d| format!("{:.1}", d.as_secs_f64() / 3600.0))
                .unwrap_or_default(),
            importance: task.importance().value().to_string(),
            status: task.status(),
            commitment: task.commitment(),
            association_id: task.association_id(),
            project_id: task.project_id(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Inbox,
    Today,
    Upcoming,
    All,
    Calendar,
    Associations,
    Projects,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CalendarRange {
    Day,
    Week,
    Month,
}

impl Default for AtlasApp {
    fn default() -> Self {
        let (store, message) = match TaskStore::open_default() {
            Ok(mut store) => {
                let error = associations::ensure_defaults(&mut store)
                    .err()
                    .map(|error| format!("Could not prepare associations: {error}"));
                (Some(store), error)
            }
            Err(error) => (None, Some(format!("Could not open Atlas data: {error}"))),
        };
        Self {
            store,
            view: View::Inbox,
            draft: String::new(),
            message,
            calendar_date: chrono::Local::now().date_naive(),
            calendar_range: CalendarRange::Week,
            properties: DisplayProperties {
                deadline: true,
                association: true,
                project: true,
                ..Default::default()
            },
            edit_draft: None,
            associations: associations::AssociationPanel::default(),
            planning: planning::PlanningState::default(),
            calendar: calendar::Calendar::default(),
            projects: projects::ProjectPanel::default(),
        }
    }
}

impl eframe::App for AtlasApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(store) = &self.store {
            self.planning.poll(store);
        }
        if self.planning.is_running() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        ctx.set_visuals(egui::Visuals::light());
        let ink = Color32::from_rgb(31, 38, 48);
        let muted = Color32::from_rgb(122, 132, 145);
        let accent = Color32::from_rgb(66, 104, 220);
        egui::SidePanel::left("navigation")
            .exact_width(228.0)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(Color32::from_rgb(247, 248, 250))
                    .inner_margin(egui::Margin::same(20))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(232, 235, 239))),
            )
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("ATLAS  /  MECHANICUS")
                        .size(12.0)
                        .strong()
                        .color(ink),
                );
                ui.add_space(30.0);
                ui.label(RichText::new("WORKSPACE").size(10.0).strong().color(muted));
                ui.add_space(10.0);
                for (view, label) in [
                    (View::Inbox, "Inbox"),
                    (View::Today, "Today"),
                    (View::Upcoming, "Upcoming"),
                    (View::All, "All tasks"),
                    (View::Calendar, "Calendar"),
                    (View::Associations, "Associations"),
                    (View::Projects, "Projects"),
                ] {
                    let selected = self.view == view;
                    let text =
                        RichText::new(label)
                            .size(14.0)
                            .color(if selected { accent } else { ink });
                    if ui
                        .add(
                            egui::Button::new(text)
                                .selected(selected)
                                .min_size([184.0, 38.0].into()),
                        )
                        .clicked()
                    {
                        self.view = view;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("Local data | Atlas Core")
                            .size(11.0)
                            .color(muted),
                    );
                    ui.add_space(8.0);
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(52, 36)),
            )
            .show(ctx, |ui| {
                let title = match self.view {
                    View::Inbox => "Inbox",
                    View::Today => "Today",
                    View::Upcoming => "Upcoming",
                    View::All => "All tasks",
                    View::Calendar => "Calendar",
                    View::Associations => "Associations",
                    View::Projects => "Projects",
                };
                if self.view == View::Projects {
                    if let Some(store) = &mut self.store {
                        self.projects.show(ui, store, ink, muted);
                    }
                    return;
                }
                if self.view == View::Associations {
                    if let Some(store) = &mut self.store {
                        self.associations.show(ui, store, ink, muted);
                    } else {
                        ui.label("Atlas data store is unavailable.");
                    }
                    return;
                }
                if self.view == View::Calendar {
                    self.render_calendar(ui, ink, muted, accent);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.heading(RichText::new(title).size(28.0).strong().color(ink));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let count = self
                            .store
                            .as_ref()
                            .map(|s| {
                                s.list_tasks()
                                    .iter()
                                    .filter(|t| t.status() == TaskStatus::Pending)
                                    .count()
                            })
                            .unwrap_or(0);
                        ui.label(
                            RichText::new(format!("{count} open"))
                                .size(12.0)
                                .color(muted),
                        );
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("A clear view of what needs your attention.")
                        .size(14.0)
                        .color(muted),
                );
                ui.add_space(25.0);
                ui.horizontal(|ui| {
                    let entry_width = (ui.available_width() - 124.0).max(100.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.draft)
                            .hint_text("Add a task...")
                            .desired_width(entry_width)
                            .margin(egui::Margin::same(12)),
                    );
                    if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.add_task();
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Add task").color(Color32::WHITE).strong(),
                            )
                            .fill(accent)
                            .min_size([112.0, 40.0].into()),
                        )
                        .clicked()
                    {
                        self.add_task();
                    }
                });
                ui.add_space(8.0);
                if let Some(message) = &self.message {
                    ui.colored_label(Color32::from_rgb(180, 67, 60), message);
                }
                ui.collapsing("Show properties", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.properties.description, "Description");
                        ui.checkbox(&mut self.properties.deadline, "Deadline");
                        ui.checkbox(&mut self.properties.estimate, "Estimate");
                        ui.checkbox(&mut self.properties.importance, "Importance");
                        ui.checkbox(&mut self.properties.status, "Status");
                        ui.checkbox(&mut self.properties.association, "Association");
                        ui.checkbox(&mut self.properties.project, "Project");
                    });
                });
                ui.add_space(18.0);
                ui.separator();
                let tasks = self
                    .store
                    .as_ref()
                    .map(|s| s.list_tasks().to_vec())
                    .unwrap_or_default();
                let today = chrono::Local::now().date_naive();
                let tasks: Vec<_> = tasks
                    .into_iter()
                    .filter(|task| match self.view {
                        View::All => true,
                        View::Inbox => {
                            task.status() == TaskStatus::Pending && task.deadline().is_none()
                        }
                        View::Today => {
                            task.status() == TaskStatus::Pending
                                && task.deadline().is_some_and(|due| due.due_date() <= today)
                        }
                        View::Upcoming => {
                            task.status() == TaskStatus::Pending
                                && task.deadline().is_some_and(|due| due.due_date() > today)
                        }
                        View::Calendar | View::Associations | View::Projects => false,
                    })
                    .collect();
                if tasks.is_empty() {
                    ui.add_space(48.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Nothing on your list yet")
                                .size(17.0)
                                .strong()
                                .color(ink),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Capture a task above and organize it when you are ready.",
                            )
                            .size(13.0)
                            .color(muted),
                        );
                    });
                }
                // Keep the full divider width; reserve scrollbar clearance inside each row.
                ui.style_mut().spacing.scroll.floating = true;
                ui.style_mut().spacing.scroll.floating_allocated_width = 0.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut complete: Vec<(TaskId, bool)> = Vec::new();
                        let mut edit = None;
                        let mut delete = Vec::new();
                        for task in tasks {
                            let association_name = self.store.as_ref().and_then(|store| {
                                store
                                    .associations()
                                    .iter()
                                    .find(|association| {
                                        Some(association.id()) == task.association_id()
                                    })
                                    .map(|association| association.name())
                            });
                            let project_name = self.store.as_ref().and_then(|store| {
                                store
                                    .projects()
                                    .iter()
                                    .find(|project| Some(project.id()) == task.project_id())
                                    .map(|project| project.name())
                            });
                            let response = task_row::show(
                                ui,
                                &task,
                                &self.properties,
                                association_name,
                                project_name,
                                ink,
                                muted,
                            );
                            if let Some(checked) = response.completion {
                                complete.push((task.id(), checked));
                            }
                            if response.edit {
                                edit = Some(EditDraft::from_task(&task));
                            }
                            if response.delete {
                                delete.push(task.id());
                            }
                            ui.separator();
                        }
                        if let Some(draft) = edit {
                            self.edit_draft = Some(draft);
                        }
                        for id in delete {
                            if let Some(store) = &mut self.store {
                                if let Err(error) = store.remove_task(id) {
                                    self.message = Some(error.to_string());
                                }
                            }
                        }
                        for (id, checked) in complete {
                            if let Some(store) = &mut self.store {
                                if let Some(mut task) = store
                                    .list_tasks()
                                    .iter()
                                    .find(|task| task.id() == id)
                                    .cloned()
                                {
                                    task.set_status(if checked {
                                        TaskStatus::Completed
                                    } else {
                                        TaskStatus::Pending
                                    });
                                    if let Err(error) = store.update(task) {
                                        self.message = Some(error.to_string());
                                    }
                                }
                            }
                        }
                    });
            });
        self.render_dialogs(ctx);
    }
}

impl AtlasApp {
    fn render_dialogs(&mut self, ctx: &egui::Context) {
        if self.edit_draft.is_some() {
            let associations = self
                .store
                .as_ref()
                .map(|store| store.associations().to_vec())
                .unwrap_or_default();
            let projects = self
                .store
                .as_ref()
                .map(|store| store.projects().to_vec())
                .unwrap_or_default();
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Edit task")
                .collapsible(false)
                .resizable(true)
                .show(ctx, |ui| {
                    if let Some(draft) = self.edit_draft.as_mut() {
                        ui.label("Name");
                        ui.text_edit_singleline(&mut draft.title);
                        ui.label("Description");
                        ui.add(egui::TextEdit::multiline(&mut draft.description).desired_rows(4));
                        ui.horizontal(|ui| {
                            ui.label("Association");
                            let previous = draft.association_id;
                            let selected = associations
                                .iter()
                                .find(|association| Some(association.id()) == draft.association_id)
                                .map_or("None", |association| association.name());
                            egui::ComboBox::from_id_salt("edit_association")
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut draft.association_id, None, "None");
                                    for association in &associations {
                                        ui.selectable_value(
                                            &mut draft.association_id,
                                            Some(association.id()),
                                            association.name(),
                                        );
                                    }
                                });
                            if draft.association_id != previous {
                                draft.project_id = None;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Project");
                            let selected = projects
                                .iter()
                                .find(|project| Some(project.id()) == draft.project_id)
                                .map_or("None", |project| project.name());
                            egui::ComboBox::from_id_salt("edit_project")
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut draft.project_id, None, "None");
                                    for project in projects.iter().filter(|project| {
                                        Some(project.association_id()) == draft.association_id
                                    }) {
                                        ui.selectable_value(
                                            &mut draft.project_id,
                                            Some(project.id()),
                                            project.name(),
                                        );
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Deadline (YYYY-MM-DD)");
                            ui.text_edit_singleline(&mut draft.deadline);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Deadline kind");
                            egui::ComboBox::from_id_salt("edit_deadline_kind")
                                .selected_text(match draft.deadline_kind {
                                    DeadlineKind::Hard => "Hard",
                                    DeadlineKind::Soft => "Soft",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.deadline_kind,
                                        DeadlineKind::Hard,
                                        "Hard",
                                    );
                                    ui.selectable_value(
                                        &mut draft.deadline_kind,
                                        DeadlineKind::Soft,
                                        "Soft",
                                    );
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Estimate (hours)");
                            ui.text_edit_singleline(&mut draft.estimate_hours);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Importance (1-5)");
                            ui.text_edit_singleline(&mut draft.importance);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Status");
                            egui::ComboBox::from_id_salt("edit_task_status")
                                .selected_text(status_name(draft.status))
                                .show_ui(ui, |ui| {
                                    for status in [
                                        TaskStatus::Pending,
                                        TaskStatus::InProgress,
                                        TaskStatus::Completed,
                                        TaskStatus::Cancelled,
                                    ] {
                                        ui.selectable_value(
                                            &mut draft.status,
                                            status,
                                            status_name(status),
                                        );
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Commitment");
                            egui::ComboBox::from_id_salt("edit_commitment")
                                .selected_text(match draft.commitment {
                                    CommitmentLevel::Required => "Required",
                                    CommitmentLevel::Optional => "Optional",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.commitment,
                                        CommitmentLevel::Required,
                                        "Required",
                                    );
                                    ui.selectable_value(
                                        &mut draft.commitment,
                                        CommitmentLevel::Optional,
                                        "Optional",
                                    );
                                });
                        });
                        ui.horizontal(|ui| {
                            save = ui.button("Save changes").clicked();
                            cancel = ui.button("Cancel").clicked();
                        });
                    }
                });
            if save {
                self.save_edit();
            }
            if cancel {
                self.edit_draft = None;
            }
        }
    }

    fn save_edit(&mut self) {
        let Some(draft) = self.edit_draft.as_ref() else {
            return;
        };
        let Some(mut task) = self.store.as_ref().and_then(|store| {
            store
                .list_tasks()
                .iter()
                .find(|task| task.id() == draft.id)
                .cloned()
        }) else {
            self.message = Some("Task was not found.".into());
            return;
        };
        let result = (|| -> Result<(), String> {
            task.set_title(draft.title.clone())
                .map_err(|error| error.to_string())?;
            task.set_description(Some(draft.description.clone()));
            let deadline = if draft.deadline.trim().is_empty() {
                None
            } else {
                let date = NaiveDate::parse_from_str(draft.deadline.trim(), "%Y-%m-%d")
                    .map_err(|_| "Enter a deadline as YYYY-MM-DD, or leave it blank.".to_owned())?;
                Some(Deadline::new(date, draft.deadline_kind))
            };
            task.set_deadline(deadline);
            let estimate = if draft.estimate_hours.trim().is_empty() {
                None
            } else {
                let hours: f64 = draft
                    .estimate_hours
                    .trim()
                    .parse()
                    .map_err(|_| "Enter an estimate in hours, or leave it blank.".to_owned())?;
                if hours <= 0.0 || !hours.is_finite() {
                    return Err("Estimate must be greater than zero.".into());
                }
                Some(Duration::from_secs_f64(hours * 3600.0))
            };
            task.set_estimated_duration(estimate)
                .map_err(|error| error.to_string())?;
            let importance: u8 = draft
                .importance
                .trim()
                .parse()
                .map_err(|_| "Importance must be from 1 to 5.".to_owned())?;
            task.set_importance(importance)
                .map_err(|error| error.to_string())?;
            task.set_status(draft.status);
            task.set_commitment(draft.commitment);
            task.set_association_id(draft.association_id);
            task.set_project_id(draft.project_id);
            self.store
                .as_mut()
                .ok_or_else(|| "Atlas data store is unavailable.".to_owned())?
                .update(task)
                .map_err(|error| error.to_string())
        })();
        match result {
            Ok(()) => {
                self.edit_draft = None;
                self.message = None;
            }
            Err(error) => self.message = Some(error),
        }
    }

    fn render_calendar(
        &mut self,
        ui: &mut egui::Ui,
        ink: Color32,
        muted: Color32,
        accent: Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(RichText::new("Calendar").size(28.0).strong().color(ink));
            ui.add_space(18.0);
            let running = self.planning.is_running();
            if ui
                .add_enabled(
                    self.store.is_some() && !running,
                    egui::Button::new(if running {
                        "Optimizing..."
                    } else {
                        "Optimize this week"
                    }),
                )
                .clicked()
            {
                if let Some(store) = &self.store {
                    self.calendar_date = self.planning.start(store);
                    self.calendar_range = CalendarRange::Week;
                }
            }
        });
        if let Some(message) = &self.planning.message {
            ui.label(RichText::new(message).color(muted));
        }
        self.planning.show_summary(ui, muted);
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if ui.button("Previous").clicked() {
                self.move_calendar(-1);
            }
            if ui.button("Today").clicked() {
                self.calendar_date = chrono::Local::now().date_naive();
            }
            if ui.button("Next").clicked() {
                self.move_calendar(1);
            }
            ui.add_space(12.0);
            for (range, label) in [
                (CalendarRange::Day, "Day"),
                (CalendarRange::Week, "Week"),
                (CalendarRange::Month, "Month"),
            ] {
                if ui
                    .selectable_label(self.calendar_range == range, label)
                    .clicked()
                {
                    self.calendar_range = range;
                }
            }
        });
        ui.add_space(12.0);
        let title = match self.calendar_range {
            CalendarRange::Day => self.calendar_date.format("%A, %B %-d, %Y").to_string(),
            CalendarRange::Week => {
                let start = self.calendar_date
                    - DateDuration::days(self.calendar_date.weekday().num_days_from_monday() as i64);
                let end = start + DateDuration::days(6);
                format!("{} – {}", start.format("%b %-d"), end.format("%b %-d, %Y"))
            }
            CalendarRange::Month => self.calendar_date.format("%B %Y").to_string(),
        };
        ui.label(RichText::new(title).size(18.0).strong().color(ink));
        ui.add_space(12.0);
        let Some(store) = &self.store else {
            return;
        };
        let plan = self.planning.plan.as_ref();
        match self.calendar_range {
            CalendarRange::Day => {
                self.calendar
                    .time_grid(ui, store, plan, self.calendar_date, 1, (accent, muted))
            }
            CalendarRange::Week => {
                let start = self.calendar_date
                    - DateDuration::days(self.calendar_date.weekday().num_days_from_monday() as i64);
                self.calendar
                    .time_grid(ui, store, plan, start, 7, (accent, muted));
            }
            CalendarRange::Month => {
                if let Some(date) =
                    self.calendar
                        .month(ui, store, plan, self.calendar_date, accent, muted)
                {
                    self.calendar_date = date;
                    self.calendar_range = CalendarRange::Day;
                }
            }
        }
    }

    fn move_calendar(&mut self, direction: i64) {
        self.calendar_date = match self.calendar_range {
            CalendarRange::Day => self.calendar_date + DateDuration::days(direction),
            CalendarRange::Week => self.calendar_date + DateDuration::weeks(direction),
            CalendarRange::Month => {
                let first = self.calendar_date.with_day(1).unwrap_or(self.calendar_date);
                let shifted = if direction > 0 {
                    first + DateDuration::days(32)
                } else {
                    first - DateDuration::days(1)
                };
                shifted.with_day(1).unwrap_or(shifted)
            }
        };
    }

    fn add_task(&mut self) {
        let title = self.draft.trim();
        if title.is_empty() {
            return;
        }
        let result = Task::new(title)
            .map_err(|e| e.to_string())
            .and_then(|task| {
                self.store
                    .as_mut()
                    .ok_or_else(|| "Atlas data store is unavailable.".to_string())?
                    .insert(task)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(()) => {
                self.draft.clear();
                self.message = None;
            }
            Err(error) => self.message = Some(error),
        }
    }
}

fn status_name(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Pending => "Pending",
        TaskStatus::InProgress => "In progress",
        TaskStatus::Completed => "Completed",
        TaskStatus::Cancelled => "Cancelled",
    }
}
