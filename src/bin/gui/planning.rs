use atlas_mechanicus::atlas_core::domain::{
    AssociationPolicy, FixedEvent, FlexibleEvent, Project, Task, WeeklyAvailability, WorkQuota,
};
use atlas_mechanicus::atlas_core::optimizer::{FlexibleEventUnscheduledReason, UnscheduledReason};
use atlas_mechanicus::atlas_core::optimizer::{OptimizerError, WeeklyOptimizer, WeeklyPlan};
use atlas_mechanicus::atlas_core::storage::TaskStore;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone)]
struct PlanningInputs {
    tasks: Vec<Task>,
    availability: WeeklyAvailability,
    policies: Vec<AssociationPolicy>,
    fixed_events: Vec<FixedEvent>,
    flexible_events: Vec<FlexibleEvent>,
    quotas: Vec<WorkQuota>,
    projects: Vec<Project>,
}

impl PlanningInputs {
    fn from_store(store: &TaskStore) -> Self {
        Self {
            tasks: store.list_tasks().to_vec(),
            availability: store.weekly_availability().clone(),
            policies: store.association_policies().to_vec(),
            fixed_events: store.fixed_events().to_vec(),
            flexible_events: store.flexible_events().to_vec(),
            quotas: store.quotas().to_vec(),
            projects: store.projects().to_vec(),
        }
    }

    fn matches(&self, store: &TaskStore) -> bool {
        self.tasks == store.list_tasks()
            && self.availability == *store.weekly_availability()
            && self.policies == store.association_policies()
            && self.fixed_events == store.fixed_events()
            && self.flexible_events == store.flexible_events()
            && self.quotas == store.quotas()
            && self.projects == store.projects()
    }

    fn optimize(&self, week: NaiveDate) -> Result<WeeklyPlan, OptimizerError> {
        WeeklyOptimizer.optimize_with_projects(
            &self.tasks,
            &self.availability,
            week,
            &self.fixed_events,
            &self.flexible_events,
            &self.policies,
            &self.quotas,
            &self.projects,
        )
    }
}

pub(super) fn current_week(now: DateTime<Utc>, availability: &WeeklyAvailability) -> NaiveDate {
    let today = now.with_timezone(&availability.time_zone()).date_naive();
    today - Duration::days(today.weekday().num_days_from_monday() as i64)
}

/// Session-only proposals; the existing task store continues to own planning inputs.
#[derive(Default)]
pub(super) struct PlanningState {
    pub plan: Option<WeeklyPlan>,
    pub message: Option<String>,
    inputs: Option<PlanningInputs>,
    pending: Option<Receiver<Result<WeeklyPlan, OptimizerError>>>,
}

impl PlanningState {
    pub fn show_summary(&self, ui: &mut egui::Ui, muted: Color32) {
        let Some(plan) = &self.plan else {
            return;
        };
        ui.label(
            RichText::new(format!(
                "{} tasks and {} flexible events scheduled for the week of {} ({})",
                plan.scheduled_count(),
                plan.scheduled_flexible_events().len(),
                plan.week_start(),
                plan.time_zone()
            ))
            .size(12.0)
            .color(muted),
        );
        ui.label(
            RichText::new("Plan for this session. Hover over a name to see its scheduled time.")
                .size(11.0)
                .color(muted),
        );
        if !plan.unscheduled().is_empty() || !plan.unscheduled_flexible_events().is_empty() {
            ui.collapsing("Unscheduled / excluded", |ui| {
                for task in plan.unscheduled() {
                    let reason = match task.reason() {
                        UnscheduledReason::NoEstimate => "needs an estimated duration",
                        UnscheduledReason::AlreadyCompleted => "already completed",
                        UnscheduledReason::Cancelled => "cancelled",
                        UnscheduledReason::ProjectTimeLimit => {
                            "would exceed the project's weekly time limit"
                        }
                        UnscheduledReason::CannotFitWithinWeekAndHardDeadline => {
                            "cannot fit individually within the week, windows, and hard deadline"
                        }
                        UnscheduledReason::LeftOutToMaximizeTaskCount => {
                            "conflicts with the selected plan"
                        }
                    };
                    ui.label(format!("{}: {reason}", task.title()));
                }
                for event in plan.unscheduled_flexible_events() {
                    let reason = match event.reason() {
                        FlexibleEventUnscheduledReason::NoAvailableSlotInWindow => {
                            "cannot fit within its window"
                        }
                        FlexibleEventUnscheduledReason::LeftOutToMaximizeFlexibleEvents => {
                            "conflicts with other selected flexible events"
                        }
                    };
                    ui.label(format!("{}: {reason}", event.title()));
                }
            });
        }
        if !plan.quota_progress().is_empty() {
            ui.collapsing("Quota progress", |ui| {
                for quota in plan.quota_progress() {
                    ui.label(format!(
                        "{}: {:.1} / {:.1} hours",
                        quota.quota_name(),
                        quota.total().as_secs_f64() / 3600.0,
                        quota.target().as_secs_f64() / 3600.0
                    ));
                }
            });
        }
        if !plan.project_progress().is_empty() {
            ui.collapsing("Project time", |ui| {
                for project in plan.project_progress() {
                    let scheduled = project.scheduled_time.as_secs_f64() / 3600.0;
                    ui.label(match project.limit {
                        Some(limit) => format!(
                            "{}: {scheduled:.1} / {:.1} hours",
                            project.project_name,
                            limit.as_secs_f64() / 3600.0
                        ),
                        None => {
                            format!("{}: {scheduled:.1} hours (uncapped)", project.project_name)
                        }
                    });
                }
            });
        }
    }

    pub fn is_running(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(&mut self, store: &TaskStore) -> NaiveDate {
        let week = current_week(Utc::now(), store.weekly_availability());
        let inputs = PlanningInputs::from_store(store);
        self.inputs = Some(inputs.clone());
        self.plan = None;
        self.message = None;
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(receiver);
        // Keep the UI responsive while the existing exact optimizer searches.
        std::thread::spawn(move || {
            let _ = sender.send(inputs.optimize(week));
        });
        week
    }

    pub fn poll(&mut self, store: &TaskStore) {
        let inputs_match = self
            .inputs
            .as_ref()
            .is_some_and(|inputs| inputs.matches(store));
        if self.plan.is_some() && !inputs_match {
            self.plan = None;
            self.message = Some(
                "Planning inputs changed. Optimize this week again to refresh the calendar.".into(),
            );
        }
        let Some(receiver) = &self.pending else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                self.pending = None;
                if inputs_match {
                    match result {
                        Ok(plan) => self.plan = Some(plan),
                        Err(error) => self.message = Some(format!("Could not optimize: {error}")),
                    }
                } else {
                    self.message =
                        Some("Planning inputs changed. Optimize this week again.".into());
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.message =
                    Some("Optimization stopped before returning a plan. Try again.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_mechanicus::atlas_core::domain::{AssociationId, AssociationWindowType, Weekday};
    use chrono::{NaiveTime, TimeZone};

    #[test]
    fn uses_the_configured_local_week_at_utc_boundary() {
        let availability = WeeklyAvailability::new(chrono_tz::America::New_York);
        let now = Utc.with_ymd_and_hms(2026, 12, 28, 1, 0, 0).unwrap();
        assert_eq!(
            current_week(now, &availability),
            NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
        );
    }

    #[test]
    fn schedules_all_42_half_hour_work_tasks_within_policy() {
        let id = AssociationId::new();
        let mut policy = AssociationPolicy::new(id);
        for day in Weekday::ALL.into_iter().take(5) {
            policy
                .add_window(
                    AssociationWindowType::HardAllowed,
                    day,
                    NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
                    NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
                )
                .unwrap();
        }
        let tasks: Vec<_> = (0..42)
            .map(|index| {
                let mut task = Task::new(format!("Task {index}")).unwrap();
                task.set_association_id(Some(id));
                task.set_estimated_duration(Some(std::time::Duration::from_secs(1800)))
                    .unwrap();
                task
            })
            .collect();
        let availability = WeeklyAvailability::new(chrono_tz::America::New_York);
        let inputs = PlanningInputs {
            tasks: tasks.clone(),
            availability,
            policies: vec![policy.clone()],
            fixed_events: vec![],
            flexible_events: vec![],
            quotas: vec![],
            projects: vec![],
        };
        let plan = inputs
            .optimize(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap())
            .unwrap();
        assert_eq!(plan.scheduled_count(), 42);
        assert!(plan.unscheduled().is_empty());
        let mut expected = tasks
            .iter()
            .map(|task| (*task.created_at(), task.id().as_uuid()))
            .collect::<Vec<_>>();
        expected.sort();
        assert_eq!(
            plan.scheduled()
                .iter()
                .map(|task| task.task_id().as_uuid())
                .collect::<Vec<_>>(),
            expected.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
        );
        for task in plan.scheduled() {
            let local = task.start().with_timezone(&plan.time_zone());
            assert!(policy.is_allowed_at(local.date_naive(), local.time()));
            assert_eq!(task.end() - task.start(), Duration::minutes(30));
        }
    }
}
