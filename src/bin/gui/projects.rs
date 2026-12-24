use atlas_mechanicus::atlas_core::domain::ProjectId;
use atlas_mechanicus::atlas_core::optimizer::project_allowances;
use atlas_mechanicus::atlas_core::storage::TaskStore;
use chrono::Utc;
use eframe::egui::{self, Color32, RichText};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct ProjectPanel {
    limits: HashMap<ProjectId, String>,
    message: Option<Result<String, String>>,
}

impl ProjectPanel {
    pub fn show(&mut self, ui: &mut egui::Ui, store: &mut TaskStore, ink: Color32, muted: Color32) {
        ui.heading(RichText::new("Projects").size(28.0).color(ink));
        ui.label(
            RichText::new(
                "Group tasks and limit each project's share of its association's usable week.",
            )
            .color(muted),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Leave the cap blank for no limit. Caps are maximums, not reserved time.",
            )
            .size(12.0)
            .color(muted),
        );
        let week = super::planning::current_week(Utc::now(), store.weekly_availability());
        ui.label(
            RichText::new(format!(
                "Week of {week} ({})",
                store.weekly_availability().time_zone()
            ))
            .size(12.0)
            .color(muted),
        );
        let allowances = project_allowances(
            store.weekly_availability(),
            week,
            store.fixed_events(),
            store.association_policies(),
            store.projects(),
        );
        if let Some(message) = &self.message {
            match message {
                Ok(text) => {
                    ui.label(text);
                }
                Err(text) => {
                    ui.colored_label(Color32::from_rgb(180, 67, 60), text);
                }
            }
        }
        let budgets = match allowances {
            Ok(budgets) => budgets,
            Err(error) => {
                ui.label(format!("Could not calculate available time: {error}"));
                Vec::new()
            }
        };
        let mut save = None;
        egui::ScrollArea::vertical().id_salt("projects").show(ui, |ui| {
            let mut projects = store.projects().to_vec();
            projects.sort_by_key(|project| project.name().to_lowercase());
            for project in projects {
                ui.push_id(project.id().as_uuid(), |ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new(project.name()).strong().size(16.0));
                    let association = store.associations().iter().find(|association| association.id() == project.association_id()).map_or("Unknown", |association| association.name());
                    let text = self.limits.entry(project.id()).or_insert_with(|| project.weekly_limit_percent().map(|percent| percent.to_string()).unwrap_or_default());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Cap (% of {association})"));
                        ui.add(egui::TextEdit::singleline(text).desired_width(50.0).hint_text("None"));
                        if ui.button("Save").clicked() {
                            let parsed = if text.trim().is_empty() { Ok(None) } else { text.trim().parse::<u8>().map(Some).map_err(|_| "Enter a whole percentage from 0 to 100, or leave blank.".to_owned()) };
                            match parsed {
                                Ok(percent) => { let mut next = project.clone(); match next.set_weekly_limit_percent(percent) { Ok(()) => save = Some(next), Err(error) => self.message = Some(Err(error.to_string())) } },
                                Err(error) => self.message = Some(Err(error)),
                            }
                        }
                    });
                    if let Some(budget) = budgets.iter().find(|budget| budget.project_id == project.id()) {
                        let hours = budget.usable_association_time.as_secs_f64() / 3600.0;
                        let caption = match budget.limit {
                            Some(limit) => format!("{}% of {hours:.1} usable {association} hours = {:.1} hours maximum", project.weekly_limit_percent().unwrap_or_default(), limit.as_secs_f64() / 3600.0),
                            None => format!("No cap. {association} has {hours:.1} usable hours this week."),
                        };
                        ui.label(RichText::new(caption).color(muted).size(12.0));
                    }
                    let mut tasks: Vec<_> = store.list_tasks().iter().filter(|task| task.project_id() == Some(project.id())).collect();
                    tasks.sort_by_key(|task| (*task.created_at(), task.id().as_uuid()));
                    ui.collapsing(format!("{} tasks", tasks.len()), |ui| { for task in tasks { ui.add(egui::Label::new(task.title()).wrap()); } });
                    ui.separator();
                });
            }
            let ungrouped: Vec<_> = store.list_tasks().iter().filter(|task| task.project_id().is_none()).collect();
            ui.collapsing(format!("Ungrouped ({} tasks)", ungrouped.len()), |ui| { for task in ungrouped { ui.add(egui::Label::new(task.title()).wrap()); } });
        });
        if let Some(project) = save {
            self.message = Some(
                store
                    .update_project(project)
                    .map(|()| "Project cap saved. Optimize this week again to apply it.".to_owned())
                    .map_err(|error| error.to_string()),
            );
        }
    }
}
