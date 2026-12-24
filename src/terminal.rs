use std::io::{self, Write};
use std::time::Duration;

use crate::atlas_core::domain::{
    ActivityAssociation, AssociationId, AssociationPolicy, AssociationWindowType, CommitmentLevel,
    DailyTimeRange, Deadline, DeadlineKind, FixedEvent, FlexibleEvent, Task, TaskId, TaskStatus,
    Weekday, WeeklyAvailability, WorkQuota,
};
use crate::atlas_core::optimizer::{
    FlexibleEventUnscheduledReason, UnscheduledReason, WeeklyOptimizer,
};
use crate::atlas_core::storage::TaskStore;
use crate::specialists::personal_trainer::{
    ExerciseLog, Mass, MassUnit, PersonalTrainerStore, TrainingMetric, WorkoutLog, WorkoutSet,
};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

pub fn run() -> io::Result<()> {
    let mut store = open_store()?;
    let mut trainer_store = None;

    loop {
        println!("\nAtlas Mechanicus");
        println!("Welcome. Which specialist would you like to talk to?");
        println!("  1) Atlas Core — tasks, calendar, and scheduling");
        println!("  2) Personal Trainer — workout logs");
        println!("  0) Exit");

        let choice = match prompt("Selection: ") {
            Ok(choice) => choice,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error),
        };

        let result = match choice.trim() {
            "1" => run_atlas_core_menu(&mut store),
            "2" => {
                if trainer_store.is_none() {
                    trainer_store = Some(PersonalTrainerStore::open_default()?);
                }
                manage_trainer_workouts(
                    trainer_store.as_mut().expect("store was just initialized"),
                    store.weekly_availability().time_zone(),
                )
            }
            "0" | "q" | "quit" => break,
            _ => {
                println!("Choose 1, 2, or 0.");
                continue;
            }
        };

        if let Err(error) = result {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                break;
            }
            println!("Operation failed: {error}");
        }
    }

    println!("Goodbye.");
    Ok(())
}

fn run_atlas_core_menu(store: &mut TaskStore) -> io::Result<()> {
    loop {
        println!("\nAtlas Core");
        println!("  1) Add a task");
        println!("  2) List tasks");
        println!("  3) Edit a task");
        println!("  4) Remove a task");
        println!("  5) Manage association scheduling windows");
        println!("  6) Optimize this week");
        println!("  7) Manage fixed events");
        println!("  8) Manage associations");
        println!("  9) Manage work quotas");
        println!(" 10) Manage flexible events");
        println!("  0) Back to specialist selection");
        println!("Task file: {}", store.path().display());

        let choice = prompt("Selection: ")?;
        let result = match choice.trim() {
            "1" => add_task(store),
            "2" => {
                list_tasks(store);
                Ok(())
            }
            "3" => edit_task(store),
            "4" => remove_task(store),
            "5" => manage_availability(store),
            "6" => show_weekly_plan(store),
            "7" => manage_fixed_events(store),
            "8" => manage_associations(store),
            "9" => manage_quotas(store),
            "10" => manage_flexible_events(store),
            "0" | "" => return Ok(()),
            _ => {
                println!("Choose 1 through 10, or 0.");
                continue;
            }
        };
        if let Err(error) = result {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                return Err(error);
            }
            println!("Operation failed: {error}");
        }
    }
}

fn show_weekly_plan(store: &TaskStore) -> io::Result<()> {
    let availability = store.weekly_availability();
    let local_today = Utc::now()
        .with_timezone(&availability.time_zone())
        .date_naive();
    let default_week_start = local_today
        - chrono::Duration::days(i64::from(local_today.weekday().num_days_from_monday()));
    let week_start = read_week_start(default_week_start)?;
    let plan = match WeeklyOptimizer.optimize_with_projects(
        store.list_tasks(),
        availability,
        week_start,
        store.fixed_events(),
        store.flexible_events(),
        store.association_policies(),
        store.quotas(),
        store.projects(),
    ) {
        Ok(plan) => plan,
        Err(error) => {
            println!("Could not create a weekly plan: {error}");
            return Ok(());
        }
    };

    println!(
        "\nWeekly plan starting {} ({})",
        plan.week_start(),
        plan.time_zone()
    );
    println!("Scheduled {} task(s):", plan.scheduled_count());
    if plan.scheduled().is_empty() {
        println!("  No tasks fit the available time and deadline constraints.");
    }
    for item in plan.scheduled() {
        let start = item.start().with_timezone(&plan.time_zone());
        let end = item.end().with_timezone(&plan.time_zone());
        println!(
            "  {}  {}–{}",
            item.title(),
            start.format("%a %Y-%m-%d %H:%M"),
            end.format("%a %Y-%m-%d %H:%M")
        );
    }
    if !plan.scheduled_flexible_events().is_empty() {
        println!("Scheduled flexible events:");
        for item in plan.scheduled_flexible_events() {
            let start = item.start().with_timezone(&plan.time_zone());
            let end = item.end().with_timezone(&plan.time_zone());
            println!(
                "  {}  {}–{}",
                item.title(),
                start.format("%a %Y-%m-%d %H:%M"),
                end.format("%a %Y-%m-%d %H:%M")
            );
        }
    }
    for item in plan.unscheduled_flexible_events() {
        let reason = match item.reason() {
            FlexibleEventUnscheduledReason::NoAvailableSlotInWindow => {
                "no available slot in its window"
            }
            FlexibleEventUnscheduledReason::LeftOutToMaximizeFlexibleEvents => {
                "conflicts with other selected flexible events"
            }
        };
        println!(
            "Flexible event '{}' was not scheduled: {reason}.",
            item.title()
        );
    }
    if !plan.unscheduled().is_empty() {
        println!("Unscheduled or excluded tasks:");
        for item in plan.unscheduled() {
            println!("  {}: {}", item.title(), unscheduled_reason(item.reason()));
        }
    }
    if !plan.fixed_events().is_empty() {
        println!("Fixed events:");
        for event in plan.fixed_events() {
            let start = event.start().with_timezone(&plan.time_zone());
            let end = event.end().with_timezone(&plan.time_zone());
            println!(
                "  {}  {}–{}",
                event.title(),
                start.format("%a %Y-%m-%d %H:%M"),
                end.format("%a %Y-%m-%d %H:%M")
            );
        }
    }
    for credit in plan.quota_progress() {
        println!(
            "Quota '{}': {:.1}/{:.1} hours (events {:.1}, scheduled tasks {:.1}, remaining {:.1})",
            credit.quota_name(),
            credit.total().as_secs_f64() / 3600.0,
            credit.target().as_secs_f64() / 3600.0,
            credit.event_time().as_secs_f64() / 3600.0,
            credit.scheduled_task_time().as_secs_f64() / 3600.0,
            credit.remaining().as_secs_f64() / 3600.0,
        );
    }
    Ok(())
}

fn read_week_start(default: NaiveDate) -> io::Result<NaiveDate> {
    loop {
        let input = prompt(&format!(
            "Week starting Monday (YYYY-MM-DD; blank for {default}): "
        ))?;
        let date = if input.trim().is_empty() {
            default
        } else if let Ok(date) = NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d") {
            date
        } else {
            println!("Enter a date in YYYY-MM-DD format.");
            continue;
        };
        if date.weekday() == chrono::Weekday::Mon {
            return Ok(date);
        }
        println!("The selected date must be a Monday.");
    }
}

fn unscheduled_reason(reason: UnscheduledReason) -> &'static str {
    match reason {
        UnscheduledReason::NoEstimate => "no estimated duration is available",
        UnscheduledReason::AlreadyCompleted => "already completed",
        UnscheduledReason::Cancelled => "cancelled",
        UnscheduledReason::ProjectTimeLimit => "would exceed the project's weekly time limit",
        UnscheduledReason::CannotFitWithinWeekAndHardDeadline => {
            "cannot fit in the available windows within the week and hard deadline"
        }
        UnscheduledReason::LeftOutToMaximizeTaskCount => {
            "not selected by the maximum-task plan because it conflicts with selected tasks"
        }
    }
}

fn open_store() -> io::Result<TaskStore> {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => TaskStore::open_default(),
        Some(flag) if flag == "--data" => {
            let path = args.next().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Usage: cargo run -- [--data <path>]",
                )
            })?;
            if args.next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Usage: cargo run -- [--data <path>]",
                ));
            }
            TaskStore::open(path)
        }
        Some(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Usage: cargo run -- [--data <path>]",
        )),
    }
}

fn add_task(store: &mut TaskStore) -> io::Result<()> {
    println!("\nAdd task");
    let title = prompt("Title: ")?;
    let description = prompt("Description (optional): ")?;
    let importance = read_importance(3)?;
    let commitment = read_commitment(CommitmentLevel::Required)?;
    let association_id = read_association_selection(store, true)?;

    let mut task = Task::new(title).map_err(task_error)?;
    task.set_importance(importance).map_err(task_error)?;
    task.set_commitment(commitment);
    task.set_association_id(association_id);
    if !description.trim().is_empty() {
        task.set_description(Some(description));
    }

    if prompt("Add a deadline? [y/N]: ")?.eq_ignore_ascii_case("y") {
        let kind = read_deadline_kind()?;
        let deadline = read_deadline_date()?;
        task.set_deadline(Some(Deadline::new(deadline, kind)));
    }

    let estimate = prompt("Estimated work in minutes (optional): ")?;
    if !estimate.trim().is_empty() {
        task.set_estimated_duration(Some(parse_duration_minutes(&estimate)?))
            .map_err(task_error)?;
    }

    let id = task.id();
    store.insert(task)?;
    println!("Task saved with ID {}.", id.as_uuid());
    Ok(())
}

fn list_tasks(store: &TaskStore) {
    let tasks = store.list_tasks();
    if tasks.is_empty() {
        println!("\nNo tasks are stored yet.");
        return;
    }

    println!("\nStored tasks:");
    for (index, task) in tasks.iter().enumerate() {
        println!(
            "{}. {}  [{:?}, importance {}, {:?}]",
            index + 1,
            task.title(),
            task.status(),
            task.importance().value(),
            task.commitment()
        );
        let association = task
            .association_id()
            .and_then(|id| store.associations().iter().find(|item| item.id() == id));
        println!(
            "   Association: {}",
            association.map_or("none", |item| item.name())
        );
        println!("   ID: {}", task.id().as_uuid());
        if let Some(description) = task.description() {
            println!("   Description: {description}");
        }
        if let Some(deadline) = task.deadline() {
            println!(
                "   {:?} deadline: {}",
                deadline.kind(),
                deadline.due_date().format("%Y-%m-%d")
            );
        } else {
            println!("   Deadline: none");
        }
        if let Some(duration) = task.estimated_duration() {
            println!(
                "   Estimated work: {:.1} minutes",
                duration.as_secs_f64() / 60.0
            );
        } else {
            println!("   Estimated work: unknown");
        }
    }
}

fn edit_task(store: &mut TaskStore) -> io::Result<()> {
    println!("\nEdit task");
    let Some(id) = choose_task(store)? else {
        return Ok(());
    };
    let mut task = store.get_task(id).cloned().ok_or_else(task_not_found)?;

    println!("\nEditing: {}", task.title());
    println!("  1) Title");
    println!("  2) Description");
    println!("  3) Status");
    println!("  4) Importance");
    println!("  5) Commitment");
    println!("  6) Deadline");
    println!("  7) Estimated work");
    println!("  8) Association");
    println!("  0) Cancel");

    match prompt("Field to edit: ")?.trim() {
        "1" => {
            let title = prompt("New title: ")?;
            task.set_title(title).map_err(task_error)?;
        }
        "2" => {
            println!("Enter '-' to clear the description.");
            let description = prompt("New description: ")?;
            if description.trim() == "-" {
                task.set_description(None);
            } else if !description.trim().is_empty() {
                task.set_description(Some(description));
            } else {
                println!("No change made.");
                return Ok(());
            }
        }
        "3" => task.set_status(read_status(task.status())?),
        "4" => task
            .set_importance(read_importance(task.importance().value())?)
            .map_err(task_error)?,
        "5" => task.set_commitment(read_commitment(task.commitment())?),
        "6" => match prompt("Deadline [h]ard, [s]oft, [n]one (blank cancels): ")?
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "h" | "hard" => {
                let date = read_deadline_date()?;
                task.set_deadline(Some(Deadline::new(date, DeadlineKind::Hard)));
            }
            "s" | "soft" => {
                let date = read_deadline_date()?;
                task.set_deadline(Some(Deadline::new(date, DeadlineKind::Soft)));
            }
            "n" | "none" => task.set_deadline(None),
            _ => {
                println!("No change made.");
                return Ok(());
            }
        },
        "7" => {
            println!("Enter 'none' to clear the estimate.");
            let estimate = prompt("Estimated work in minutes: ")?;
            if estimate.trim().eq_ignore_ascii_case("none") {
                task.set_estimated_duration(None).map_err(task_error)?;
            } else if !estimate.trim().is_empty() {
                task.set_estimated_duration(Some(parse_duration_minutes(&estimate)?))
                    .map_err(task_error)?;
            } else {
                println!("No change made.");
                return Ok(());
            }
        }
        "8" => task.set_association_id(read_association_selection(store, true)?),
        "0" | "" => {
            println!("Edit cancelled.");
            return Ok(());
        }
        _ => {
            println!("Unknown field; no change made.");
            return Ok(());
        }
    }

    store.update_task(task)?;
    println!("Task updated.");
    Ok(())
}

fn remove_task(store: &mut TaskStore) -> io::Result<()> {
    println!("\nRemove task");
    let Some(id) = choose_task(store)? else {
        return Ok(());
    };
    let title = store
        .get_task(id)
        .map(|task| task.title().to_owned())
        .ok_or_else(task_not_found)?;
    if !confirm(&format!("Remove '{title}' permanently? [y/N]: "))? {
        println!("Removal cancelled.");
        return Ok(());
    }

    store.remove_task(id)?;
    println!("Task removed.");
    Ok(())
}

fn choose_task(store: &TaskStore) -> io::Result<Option<TaskId>> {
    list_tasks(store);
    if store.list_tasks().is_empty() {
        return Ok(None);
    }

    loop {
        let input = prompt("Task number (blank to cancel): ")?;
        if input.trim().is_empty() {
            return Ok(None);
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=store.list_tasks().len()).contains(&number) => {
                return Ok(Some(store.list_tasks()[number - 1].id()));
            }
            _ => println!("Enter a number shown in the list, or leave blank to cancel."),
        }
    }
}

fn manage_availability(store: &mut TaskStore) -> io::Result<()> {
    loop {
        show_global_availability(store.weekly_availability());
        show_association_policies(store);
        println!("  1) Manage global unavailable periods");
        println!("  2) Manage association policies");
        println!("  3) Change time zone");
        println!("  0) Back to main menu");
        match prompt("Selection: ")?.trim() {
            "1" => manage_global_unavailable(store)?,
            "2" => manage_association_policies(store)?,
            "3" => change_time_zone(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, 3, or 0."),
        }
    }
}

fn show_global_availability(availability: &WeeklyAvailability) {
    println!(
        "\nGlobal unavailable periods ({})",
        availability.time_zone()
    );
    for day in Weekday::ALL {
        let ranges = availability.unavailable_on(day);
        if ranges.is_empty() {
            continue;
        }
        println!(
            "  {day:?}: {}",
            ranges
                .iter()
                .map(format_daily_range)
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
}

fn show_association_policies(store: &TaskStore) {
    println!(
        "\nAssociation policies ({})",
        store.weekly_availability().time_zone()
    );
    if store.associations().is_empty() {
        println!("  None defined.");
        return;
    }
    for association in store.associations() {
        println!("  {}:", association.name());
        let Some(policy) = store.association_policy(association.id()) else {
            println!("    No association-specific restriction.");
            continue;
        };
        if !policy.has_allowed_windows()
            && Weekday::ALL.iter().all(|day| {
                policy
                    .windows_on(AssociationWindowType::HardForbidden, *day)
                    .is_empty()
            })
        {
            println!("    No association-specific restriction.");
            continue;
        }
        for day in Weekday::ALL {
            let allowed = policy
                .windows_on(AssociationWindowType::HardAllowed, day)
                .iter()
                .map(format_daily_range)
                .collect::<Vec<_>>()
                .join("; ");
            let forbidden = policy
                .windows_on(AssociationWindowType::HardForbidden, day)
                .iter()
                .map(format_daily_range)
                .collect::<Vec<_>>()
                .join("; ");
            if allowed.is_empty() && forbidden.is_empty() {
                continue;
            }
            println!(
                "    {day:?}: hard allowed [{}], hard forbidden [{}]",
                if allowed.is_empty() {
                    "unrestricted"
                } else {
                    &allowed
                },
                if forbidden.is_empty() {
                    "none"
                } else {
                    &forbidden
                }
            );
        }
    }
}

fn manage_global_unavailable(store: &mut TaskStore) -> io::Result<()> {
    loop {
        show_global_availability(store.weekly_availability());
        println!("  1) Add unavailable period");
        println!("  2) Remove unavailable period");
        println!("  0) Back");
        match prompt("Selection: ")?.trim() {
            "1" => {
                let weekday = read_weekday()?;
                let mut availability = store.weekly_availability().clone();
                if confirm("Block the entire day? [y/N]: ")? {
                    availability.add_all_day_off(weekday);
                } else {
                    let start = read_local_time("Start time (HH:MM): ")?;
                    let end = read_local_time("End time (HH:MM; earlier means next day): ")?;
                    availability
                        .add_unavailable_period(weekday, start, end)
                        .map_err(task_error)?;
                }
                store.set_weekly_availability(availability)?;
            }
            "2" => remove_global_unavailable(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, or 0."),
        }
    }
}

fn remove_global_unavailable(store: &mut TaskStore) -> io::Result<()> {
    let weekday = read_weekday()?;
    let ranges = store.weekly_availability().unavailable_on(weekday);
    if ranges.is_empty() {
        println!("No global unavailable periods are configured on {weekday:?}.");
        return Ok(());
    }
    for (index, range) in ranges.iter().enumerate() {
        println!("  {}. {}", index + 1, format_daily_range(range));
    }
    let Some(index) = read_list_index(ranges.len(), "Period number to remove")? else {
        return Ok(());
    };
    let mut availability = store.weekly_availability().clone();
    availability.remove_unavailable_period(weekday, index);
    store.set_weekly_availability(availability)?;
    Ok(())
}

fn manage_association_policies(store: &mut TaskStore) -> io::Result<()> {
    loop {
        show_association_policies(store);
        println!("  1) Add hard allowed window");
        println!("  2) Add hard forbidden window");
        println!("  3) Remove hard allowed window");
        println!("  4) Remove hard forbidden window");
        println!("  5) Clear an association policy");
        println!("  0) Back");
        match prompt("Selection: ")?.trim() {
            "1" => add_association_period(store, AssociationWindowType::HardAllowed)?,
            "2" => add_association_period(store, AssociationWindowType::HardForbidden)?,
            "3" => remove_association_period(store, AssociationWindowType::HardAllowed)?,
            "4" => remove_association_period(store, AssociationWindowType::HardForbidden)?,
            "5" => {
                if let Some(id) = choose_association(store)? {
                    store.remove_association_policy(id)?;
                }
            }
            "0" | "" => return Ok(()),
            _ => println!("Choose 1 through 5, or 0."),
        }
    }
}

fn choose_association(store: &TaskStore) -> io::Result<Option<AssociationId>> {
    if store.associations().is_empty() {
        println!("Define an association first in 'Manage associations'.");
        return Ok(None);
    }
    for (index, association) in store.associations().iter().enumerate() {
        println!("  {}. {}", index + 1, association.name());
    }
    let Some(index) = read_list_index(store.associations().len(), "Association number")? else {
        return Ok(None);
    };
    Ok(Some(store.associations()[index].id()))
}

fn add_association_period(store: &mut TaskStore, kind: AssociationWindowType) -> io::Result<()> {
    let Some(association_id) = choose_association(store)? else {
        return Ok(());
    };
    let weekday = read_weekday()?;
    let mut policy = store
        .association_policy(association_id)
        .cloned()
        .unwrap_or_else(|| AssociationPolicy::new(association_id));
    if confirm("Apply for the entire day? [y/N]: ")? {
        policy.add_all_day(kind, weekday);
    } else {
        let start = read_local_time("Start time (HH:MM): ")?;
        let end = read_local_time("End time (HH:MM; earlier means next day): ")?;
        policy
            .add_window(kind, weekday, start, end)
            .map_err(task_error)?;
    }
    store.set_association_policy(policy)?;
    println!("Window saved.");
    Ok(())
}

fn remove_association_period(store: &mut TaskStore, kind: AssociationWindowType) -> io::Result<()> {
    let Some(association_id) = choose_association(store)? else {
        return Ok(());
    };
    let weekday = read_weekday()?;
    let Some(mut policy) = store.association_policy(association_id).cloned() else {
        println!("No periods are configured for that association.");
        return Ok(());
    };
    let ranges = policy.windows_on(kind, weekday);
    if ranges.is_empty() {
        println!("No matching periods are configured on {weekday:?}.");
        return Ok(());
    }
    for (index, range) in ranges.iter().enumerate() {
        println!("  {}. {}", index + 1, format_daily_range(range));
    }
    let Some(index) = read_list_index(ranges.len(), "Period number to remove")? else {
        return Ok(());
    };
    policy.remove_window(kind, weekday, index);
    store.set_association_policy(policy)?;
    println!("Period removed.");
    Ok(())
}

fn manage_fixed_events(store: &mut TaskStore) -> io::Result<()> {
    loop {
        show_fixed_events(store);
        println!("  1) Add fixed event");
        println!("  2) Remove fixed event");
        println!("  3) Edit fixed event");
        println!("  0) Back to main menu");
        match prompt("Selection: ")?.trim() {
            "1" => add_fixed_event(store)?,
            "2" => remove_fixed_event(store)?,
            "3" => edit_fixed_event(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, 3, or 0."),
        }
    }
}

fn manage_flexible_events(store: &mut TaskStore) -> io::Result<()> {
    loop {
        show_flexible_events(store);
        println!("  1) Add flexible event");
        println!("  2) Remove flexible event");
        println!("  0) Back to main menu");
        match prompt("Selection: ")?.trim() {
            "1" => add_flexible_event(store)?,
            "2" => remove_flexible_event(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, or 0."),
        }
    }
}

fn show_flexible_events(store: &TaskStore) {
    let zone = store.weekly_availability().time_zone();
    println!("\nFlexible events ({zone})");
    if store.flexible_events().is_empty() {
        println!("  None configured.");
        return;
    }
    for (index, event) in store.flexible_events().iter().enumerate() {
        let start = event.window_start().with_timezone(&zone);
        let end = event.window_end().with_timezone(&zone);
        let association = event
            .association_id()
            .and_then(|id| store.associations().iter().find(|item| item.id() == id))
            .map_or("unclassified", |item| item.name());
        println!(
            "  {}. {}  window {}–{}; duration {} min ({association})",
            index + 1,
            event.title(),
            start.format("%a %Y-%m-%d %H:%M"),
            end.format("%a %Y-%m-%d %H:%M"),
            event.duration().as_secs() / 60
        );
    }
}

fn add_flexible_event(store: &mut TaskStore) -> io::Result<()> {
    println!("\nAdd flexible event (optimizer starts are on 30-minute boundaries)");
    let title = prompt("Title: ")?;
    let zone = store.weekly_availability().time_zone();
    let window_start = read_event_datetime(zone, "Window start")?;
    let window_end = read_event_datetime(zone, "Window end")?;
    let duration = loop {
        let input = prompt("Ideal duration in minutes (positive multiple of 30): ")?;
        match input.trim().parse::<u64>() {
            Ok(minutes) if minutes > 0 && minutes % 30 == 0 => {
                break Duration::from_secs(minutes * 60)
            }
            _ => println!("Enter a positive number of minutes divisible by 30."),
        }
    };
    let association_id = read_association_selection(store, true)?;
    let event = FlexibleEvent::new(title, window_start, window_end, duration, association_id)
        .map_err(task_error)?;
    store.insert_flexible_event(event)?;
    println!("Flexible event saved.");
    Ok(())
}

fn remove_flexible_event(store: &mut TaskStore) -> io::Result<()> {
    if store.flexible_events().is_empty() {
        println!("There are no flexible events to remove.");
        return Ok(());
    }
    let index = loop {
        let input = prompt("Flexible event number to remove (blank cancels): ")?;
        if input.trim().is_empty() {
            return Ok(());
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=store.flexible_events().len()).contains(&number) => {
                break number - 1
            }
            _ => println!("Enter one of the listed flexible event numbers."),
        }
    };
    let removed = store.remove_flexible_event(index)?;
    println!("Removed '{}'.", removed.title());
    Ok(())
}

fn manage_trainer_workouts(store: &mut PersonalTrainerStore, time_zone: Tz) -> io::Result<()> {
    loop {
        println!("\nPersonal Trainer");
        println!("  1) Record completed workout");
        println!("  2) List workout logs");
        println!("  3) Remove workout log");
        println!("  0) Back to specialist selection");
        match prompt("Selection: ")?.trim() {
            "1" => add_trainer_workout(store, time_zone)?,
            "2" => show_trainer_workouts(store, time_zone),
            "3" => remove_trainer_workout(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, 3, or 0."),
        }
    }
}

fn show_trainer_workouts(store: &PersonalTrainerStore, time_zone: Tz) {
    println!("\nCompleted workout logs");
    if store.workouts().is_empty() {
        println!("  None recorded.");
        return;
    }
    for (index, workout) in store.workouts().iter().enumerate() {
        println!(
            "  {}. {}",
            index + 1,
            workout
                .performed_at()
                .with_timezone(&time_zone)
                .format("%Y-%m-%d %H:%M %Z")
        );
        for exercise in workout.exercises() {
            println!("     {}:", exercise.name());
            for (set_index, set) in exercise.sets().iter().enumerate() {
                let load = set.load().map_or_else(String::new, |load| {
                    format!(" @ {:.1} {}", load.amount(), load.unit())
                });
                let rest = set.rest_after().map_or_else(String::new, |duration| {
                    format!("; rest {} sec", duration.as_secs())
                });
                println!(
                    "       Set {}: {} reps{}{}",
                    set_index + 1,
                    set.repetitions(),
                    load,
                    rest
                );
            }
        }
        for metric in workout.metrics() {
            match metric {
                TrainingMetric::BodyMass { measured_at, mass } => println!(
                    "     Body mass: {:.1} {} ({})",
                    mass.amount(),
                    mass.unit(),
                    measured_at.with_timezone(&time_zone).format("%H:%M %Z")
                ),
                TrainingMetric::HeartRateBpm {
                    measured_at,
                    beats_per_minute,
                } => println!(
                    "     Heart rate: {beats_per_minute} bpm ({})",
                    measured_at.with_timezone(&time_zone).format("%H:%M %Z")
                ),
            }
        }
        if let Some(notes) = workout.notes() {
            println!("     Notes: {notes}");
        }
    }
}

fn add_trainer_workout(store: &mut PersonalTrainerStore, time_zone: Tz) -> io::Result<()> {
    println!("\nRecord completed workout");
    let performed_at = read_event_datetime(time_zone, "Workout")?;
    let exercise_count = read_positive_count("Number of exercises: ")?;
    let mut exercises = Vec::with_capacity(exercise_count);
    for exercise_index in 0..exercise_count {
        println!("Exercise {}", exercise_index + 1);
        let name = prompt("Name: ")?;
        let set_count = read_positive_count("Number of sets: ")?;
        let mut sets = Vec::with_capacity(set_count);
        for set_index in 0..set_count {
            println!("  Set {}", set_index + 1);
            let repetitions = read_positive_repetitions()?;
            let load_input = prompt("  Load (blank if bodyweight/no load): ")?;
            let load = if load_input.trim().is_empty() {
                None
            } else {
                Some(read_mass(&load_input)?)
            };
            let rest_input = prompt("  Rest after set in seconds (optional): ")?;
            let rest = if rest_input.trim().is_empty() {
                None
            } else {
                let seconds = rest_input.trim().parse::<u64>().map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Rest must be a positive number of seconds.",
                    )
                })?;
                if seconds == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Rest must be positive.",
                    ));
                }
                Some(Duration::from_secs(seconds))
            };
            sets.push(WorkoutSet::new(repetitions, load, rest).map_err(task_error)?);
        }
        exercises.push(ExerciseLog::new(name, sets).map_err(task_error)?);
    }

    let mut metrics = Vec::new();
    if prompt("Record body mass? [y/N]: ")?.eq_ignore_ascii_case("y") {
        let value = prompt("Body mass: ")?.trim().parse::<f64>().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "Enter a positive body mass.")
        })?;
        let mass = read_mass_with_amount(value)?;
        metrics.push(TrainingMetric::body_mass(performed_at, mass));
    }
    if prompt("Record heart rate? [y/N]: ")?.eq_ignore_ascii_case("y") {
        let bpm = prompt("Heart rate in bpm: ")?
            .trim()
            .parse::<u16>()
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Enter a heart rate from 1 to 300 bpm.",
                )
            })?;
        metrics.push(TrainingMetric::heart_rate(performed_at, bpm).map_err(task_error)?);
    }
    let notes = prompt("Notes (optional): ")?;
    let workout =
        WorkoutLog::new(performed_at, exercises, metrics, Some(notes)).map_err(task_error)?;
    store.insert(workout)?;
    println!("Workout log saved to {}.", store.path().display());
    Ok(())
}

fn read_mass(input: &str) -> io::Result<Mass> {
    let amount = input
        .trim()
        .parse::<f64>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Enter a positive mass value."))?;
    read_mass_with_amount(amount)
}

fn read_mass_with_amount(amount: f64) -> io::Result<Mass> {
    let unit = loop {
        match prompt("Unit [lb/kg]: ")?
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "lb" | "lbs" => break MassUnit::Pounds,
            "kg" | "kgs" => break MassUnit::Kilograms,
            _ => println!("Enter lb or kg."),
        }
    };
    Mass::new(amount, unit).map_err(task_error)
}

fn read_positive_count(prompt_text: &str) -> io::Result<usize> {
    loop {
        let input = prompt(prompt_text)?;
        match input.trim().parse::<usize>() {
            Ok(count) if (1..=100).contains(&count) => return Ok(count),
            _ => println!("Enter a whole number from 1 to 100."),
        }
    }
}

fn read_positive_repetitions() -> io::Result<u16> {
    loop {
        let input = prompt("  Repetitions: ")?;
        match input.trim().parse::<u16>() {
            Ok(repetitions) if repetitions > 0 => return Ok(repetitions),
            _ => println!("Enter a whole number from 1 to 65535."),
        }
    }
}

fn remove_trainer_workout(store: &mut PersonalTrainerStore) -> io::Result<()> {
    if store.workouts().is_empty() {
        println!("There are no workout logs to remove.");
        return Ok(());
    }
    let index = loop {
        let input = prompt("Workout number to remove (blank cancels): ")?;
        if input.trim().is_empty() {
            return Ok(());
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=store.workouts().len()).contains(&number) => break number - 1,
            _ => println!("Enter one of the listed workout numbers."),
        }
    };
    let id = store.workouts()[index].id();
    let removed = store.remove(id)?;
    println!("Removed workout from {}.", removed.performed_at());
    Ok(())
}

fn show_fixed_events(store: &TaskStore) {
    println!(
        "\nFixed events ({})",
        store.weekly_availability().time_zone()
    );
    if store.fixed_events().is_empty() {
        println!("  None configured.");
        return;
    }
    for (index, event) in store.fixed_events().iter().enumerate() {
        let start = event
            .start()
            .with_timezone(&store.weekly_availability().time_zone());
        let end = event
            .end()
            .with_timezone(&store.weekly_availability().time_zone());
        let association = event
            .association_id()
            .and_then(|id| store.associations().iter().find(|item| item.id() == id));
        let association =
            association.map_or_else(|| "unclassified".to_owned(), |item| item.name().to_owned());
        println!(
            "  {}. {}  {}–{} ({association})",
            index + 1,
            event.title(),
            start.format("%a %Y-%m-%d %H:%M"),
            end.format("%a %Y-%m-%d %H:%M")
        );
    }
}

fn add_fixed_event(store: &mut TaskStore) -> io::Result<()> {
    println!("\nAdd fixed event");
    let title = prompt("Title: ")?;
    let zone = store.weekly_availability().time_zone();
    let start = read_event_datetime(zone, "Start")?;
    let end = read_event_datetime(zone, "End")?;
    let association_id = read_association_selection(store, true)?;
    let event = FixedEvent::new(title, start, end, association_id).map_err(task_error)?;
    store.insert_fixed_event(event)?;
    println!("Fixed event saved.");
    Ok(())
}

fn remove_fixed_event(store: &mut TaskStore) -> io::Result<()> {
    if store.fixed_events().is_empty() {
        println!("There are no fixed events to remove.");
        return Ok(());
    }
    let index = loop {
        let input = prompt("Event number to remove (blank cancels): ")?;
        if input.trim().is_empty() {
            return Ok(());
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=store.fixed_events().len()).contains(&number) => break number - 1,
            _ => println!("Enter one of the listed event numbers."),
        }
    };
    let removed = store.remove_fixed_event(index)?;
    println!("Removed '{}'.", removed.title());
    Ok(())
}

fn edit_fixed_event(store: &mut TaskStore) -> io::Result<()> {
    if store.fixed_events().is_empty() {
        println!("There are no fixed events to edit.");
        return Ok(());
    }
    let index = loop {
        let input = prompt("Event number to edit (blank cancels): ")?;
        if input.trim().is_empty() {
            return Ok(());
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=store.fixed_events().len()).contains(&number) => break number - 1,
            _ => println!("Enter one of the listed event numbers."),
        }
    };

    let current = &store.fixed_events()[index];
    let zone = store.weekly_availability().time_zone();
    println!(
        "Editing '{}' (leave a field blank to keep it).",
        current.title()
    );
    let title_input = prompt(&format!("Title [{}]: ", current.title()))?;
    let title = if title_input.trim().is_empty() {
        current.title().to_owned()
    } else {
        title_input
    };
    let start = read_edit_event_datetime(zone, "Start", current.start())?;
    let end = read_edit_event_datetime(zone, "End", current.end())?;
    let association_id = read_edit_association_selection(store, current.association_id())?;
    let event = FixedEvent::new(title, start, end, association_id).map_err(task_error)?;
    store.update_fixed_event(index, event)?;
    println!("Fixed event updated.");
    Ok(())
}

fn read_edit_association_selection(
    store: &TaskStore,
    current: Option<AssociationId>,
) -> io::Result<Option<AssociationId>> {
    println!("Association (blank keeps current, 0 clears):");
    for (index, association) in store.associations().iter().enumerate() {
        println!("  {}. {}", index + 1, association.name());
    }
    loop {
        let input = prompt("Association number: ")?;
        if input.trim().is_empty() {
            return Ok(current);
        }
        match input.trim().parse::<usize>() {
            Ok(0) => return Ok(None),
            Ok(number) if (1..=store.associations().len()).contains(&number) => {
                return Ok(Some(store.associations()[number - 1].id()));
            }
            _ => println!("Choose a listed association, 0 to clear, or blank to keep it."),
        }
    }
}

fn manage_associations(store: &mut TaskStore) -> io::Result<()> {
    loop {
        println!("\nActivity associations:");
        for (index, association) in store.associations().iter().enumerate() {
            println!("  {}. {}", index + 1, association.name());
        }
        if store.associations().is_empty() {
            println!("  None defined.");
        }
        println!("  1) Add association");
        println!("  2) Remove association");
        println!("  0) Back");
        match prompt("Selection: ")?.trim() {
            "1" => {
                let name =
                    prompt("Association name (for example Work, Research, Class, Personal): ")?;
                store.insert_association(ActivityAssociation::new(name).map_err(task_error)?)?;
            }
            "2" => {
                let Some(index) =
                    read_list_index(store.associations().len(), "Association number to remove: ")?
                else {
                    continue;
                };
                store.remove_association(index)?;
            }
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, or 0."),
        }
    }
}

fn manage_quotas(store: &mut TaskStore) -> io::Result<()> {
    loop {
        println!("\nWeekly work quotas:");
        for (index, quota) in store.quotas().iter().enumerate() {
            let association = store
                .associations()
                .iter()
                .find(|item| item.id() == quota.association_id());
            println!(
                "  {}. {}: {:.1} hours [{}]",
                index + 1,
                quota.name(),
                quota.target().as_secs_f64() / 3600.0,
                association.map_or("unknown", |item| item.name())
            );
        }
        if store.quotas().is_empty() {
            println!("  None defined.");
        }
        println!("  1) Add weekly quota");
        println!("  2) Remove quota");
        println!("  0) Back");
        match prompt("Selection: ")?.trim() {
            "1" => {
                if store.associations().is_empty() {
                    println!("Define an activity association first.");
                    continue;
                }
                let name = prompt("Quota name (for example Weekly work): ")?;
                let Some(association_id) = read_association_selection(store, false)? else {
                    continue;
                };
                let hours = prompt("Weekly target hours: ")?;
                let target = parse_duration_hours(&hours)?;
                store.insert_quota(
                    WorkQuota::new(name, association_id, target).map_err(task_error)?,
                )?;
            }
            "2" => {
                let Some(index) =
                    read_list_index(store.quotas().len(), "Quota number to remove: ")?
                else {
                    continue;
                };
                store.remove_quota(index)?;
            }
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, or 0."),
        }
    }
}

fn read_association_selection(
    store: &TaskStore,
    allow_none: bool,
) -> io::Result<Option<AssociationId>> {
    if store.associations().is_empty() {
        if allow_none {
            return Ok(None);
        }
        println!("No associations are defined yet.");
        return Ok(None);
    }
    println!("Associations:");
    for (index, association) in store.associations().iter().enumerate() {
        println!("  {}. {}", index + 1, association.name());
    }
    if allow_none {
        println!("  0. None");
    }
    loop {
        let input = prompt("Association number: ")?;
        match input.trim().parse::<usize>() {
            Ok(0) if allow_none => return Ok(None),
            Ok(number) if (1..=store.associations().len()).contains(&number) => {
                return Ok(Some(store.associations()[number - 1].id()));
            }
            _ => println!("Choose one of the listed associations."),
        }
    }
}

fn read_list_index(length: usize, prompt_text: &str) -> io::Result<Option<usize>> {
    if length == 0 {
        println!("Nothing is configured to remove.");
        return Ok(None);
    }
    loop {
        let input = prompt(&format!("{prompt_text} (blank cancels) "))?;
        if input.trim().is_empty() {
            return Ok(None);
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=length).contains(&number) => return Ok(Some(number - 1)),
            _ => println!("Choose one of the listed numbers, or leave blank to cancel."),
        }
    }
}

fn parse_duration_hours(input: &str) -> io::Result<Duration> {
    let hours = input.trim().parse::<f64>().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Enter a positive number of hours.",
        )
    })?;
    if !hours.is_finite() || hours <= 0.0 || hours > u64::MAX as f64 / 3600.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Quota target must be a positive, finite number of hours.",
        ));
    }
    Ok(Duration::from_secs_f64(hours * 3600.0))
}

fn read_event_datetime(zone: Tz, edge: &str) -> io::Result<DateTime<Utc>> {
    loop {
        let date = read_date(&format!("{edge} date (YYYY-MM-DD): "))?;
        let time = read_local_time(&format!("{edge} time (HH:MM): "))?;
        match zone.from_local_datetime(&date.and_time(time)) {
            chrono::LocalResult::Single(value) => return Ok(value.with_timezone(&Utc)),
            chrono::LocalResult::Ambiguous(_, _) => {
                println!(
                    "That local time occurs twice because of a clock change; choose another time."
                );
            }
            chrono::LocalResult::None => {
                println!("That local time does not exist because of a clock change; choose another time.");
            }
        }
    }
}

fn read_edit_event_datetime(
    zone: Tz,
    edge: &str,
    current: DateTime<Utc>,
) -> io::Result<DateTime<Utc>> {
    let local = current.with_timezone(&zone);
    loop {
        let date_input = prompt(&format!(
            "{edge} date [{}] (YYYY-MM-DD; blank keeps current): ",
            local.format("%Y-%m-%d")
        ))?;
        let date = if date_input.trim().is_empty() {
            local.date_naive()
        } else if let Ok(date) = NaiveDate::parse_from_str(date_input.trim(), "%Y-%m-%d") {
            date
        } else {
            println!("Enter a date in YYYY-MM-DD format.");
            continue;
        };
        let time_input = prompt(&format!(
            "{edge} time [{}] (HH:MM; blank keeps current): ",
            local.format("%H:%M")
        ))?;
        let time = if time_input.trim().is_empty() {
            local.time()
        } else if let Ok(time) = NaiveTime::parse_from_str(time_input.trim(), "%H:%M") {
            time
        } else {
            println!("Enter a time in HH:MM format.");
            continue;
        };
        match zone.from_local_datetime(&date.and_time(time)) {
            chrono::LocalResult::Single(value) => return Ok(value.with_timezone(&Utc)),
            chrono::LocalResult::Ambiguous(_, _) => println!(
                "That local time occurs twice because of a clock change; choose another time."
            ),
            chrono::LocalResult::None => println!(
                "That local time does not exist because of a clock change; choose another time."
            ),
        }
    }
}

fn read_date(prompt_text: &str) -> io::Result<NaiveDate> {
    loop {
        let input = prompt(prompt_text)?;
        match NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d") {
            Ok(date) => return Ok(date),
            Err(_) => println!("Enter a date in YYYY-MM-DD format."),
        }
    }
}

fn format_daily_range(range: &DailyTimeRange) -> String {
    let end = if range.end_minute() == 1440 {
        "24:00".to_owned()
    } else {
        range.end_time().format("%H:%M").to_string()
    };
    format!("{}–{}", range.start_time().format("%H:%M"), end)
}

fn change_time_zone(store: &mut TaskStore) -> io::Result<()> {
    println!("Use an IANA time zone such as America/Indianapolis or Europe/London.");
    let input = prompt("Time zone: ")?;
    let time_zone = input
        .trim()
        .parse::<Tz>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Unknown IANA time zone."))?;
    let mut availability = store.weekly_availability().clone();
    availability.set_time_zone(time_zone);
    store.set_weekly_availability(availability)?;
    println!("Time zone updated.");
    Ok(())
}

fn read_weekday() -> io::Result<Weekday> {
    loop {
        let input = prompt("Day [Mon, Tue, Wed, Thu, Fri, Sat, Sun]: ")?;
        match input.trim().to_ascii_lowercase().as_str() {
            "mon" | "monday" => return Ok(Weekday::Monday),
            "tue" | "tues" | "tuesday" => return Ok(Weekday::Tuesday),
            "wed" | "wednesday" => return Ok(Weekday::Wednesday),
            "thu" | "thur" | "thurs" | "thursday" => return Ok(Weekday::Thursday),
            "fri" | "friday" => return Ok(Weekday::Friday),
            "sat" | "saturday" => return Ok(Weekday::Saturday),
            "sun" | "sunday" => return Ok(Weekday::Sunday),
            _ => println!("Enter a weekday name or abbreviation."),
        }
    }
}

fn read_local_time(prompt_text: &str) -> io::Result<NaiveTime> {
    loop {
        let input = prompt(prompt_text)?;
        match NaiveTime::parse_from_str(input.trim(), "%H:%M") {
            Ok(time) => return Ok(time),
            Err(_) => println!("Enter a time in 24-hour HH:MM format."),
        }
    }
}

fn read_status(current: TaskStatus) -> io::Result<TaskStatus> {
    loop {
        let input = prompt(&format!(
            "Status [p]ending, [i]n-progress, [c]ompleted, cance[l]led (current {current:?}): "
        ))?;
        match input.trim().to_ascii_lowercase().as_str() {
            "" => return Ok(current),
            "p" | "pending" => return Ok(TaskStatus::Pending),
            "i" | "in-progress" | "inprogress" => return Ok(TaskStatus::InProgress),
            "c" | "completed" => return Ok(TaskStatus::Completed),
            "l" | "cancelled" | "canceled" => return Ok(TaskStatus::Cancelled),
            _ => println!("Choose pending, in-progress, completed, or cancelled."),
        }
    }
}

fn read_importance(default: u8) -> io::Result<u8> {
    loop {
        let input = prompt(&format!(
            "Importance [1 very low, 2 low, 3 normal, 4 high, 5 critical] (default {default}): "
        ))?;
        match input.trim() {
            "" => return Ok(default),
            "1" => return Ok(1),
            "2" => return Ok(2),
            "3" => return Ok(3),
            "4" => return Ok(4),
            "5" => return Ok(5),
            _ => println!("Enter a number from 1 to 5."),
        }
    }
}

fn read_commitment(default: CommitmentLevel) -> io::Result<CommitmentLevel> {
    loop {
        let input = prompt(&format!(
            "Commitment [r]equired/[o]ptional (current {default:?}): "
        ))?;
        match input.trim().to_ascii_lowercase().as_str() {
            "" => return Ok(default),
            "r" | "required" => return Ok(CommitmentLevel::Required),
            "o" | "optional" => return Ok(CommitmentLevel::Optional),
            _ => println!("Choose required or optional."),
        }
    }
}

fn read_deadline_kind() -> io::Result<DeadlineKind> {
    loop {
        let input = prompt("Deadline kind [h]ard/[s]oft: ")?;
        match input.trim().to_ascii_lowercase().as_str() {
            "h" | "hard" => return Ok(DeadlineKind::Hard),
            "s" | "soft" => return Ok(DeadlineKind::Soft),
            _ => println!("Choose hard or soft."),
        }
    }
}

fn read_deadline_date() -> io::Result<NaiveDate> {
    loop {
        let input = prompt("Deadline date (YYYY-MM-DD): ")?;
        match NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d") {
            Ok(date) => return Ok(date),
            Err(_) => println!("Enter a calendar date in YYYY-MM-DD format."),
        }
    }
}

fn parse_duration_minutes(input: &str) -> io::Result<Duration> {
    let minutes = input.trim().parse::<u64>().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Enter a positive whole number of minutes.",
        )
    })?;
    if minutes == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Estimated duration must be greater than zero.",
        ));
    }
    let seconds = minutes
        .checked_mul(60)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Duration is too large."))?;
    Ok(Duration::from_secs(seconds))
}

fn confirm(message: &str) -> io::Result<bool> {
    loop {
        match prompt(message)?.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "" | "n" | "no" => return Ok(false),
            _ => println!("Please answer y or n."),
        }
    }
}

fn prompt(message: &str) -> io::Result<String> {
    print!("{message}");
    io::stdout().flush()?;
    let mut input = String::new();
    if io::stdin().read_line(&mut input)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Input stream closed.",
        ));
    }
    Ok(input.trim_end().to_owned())
}

fn task_error(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

fn task_not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "Task was not found.")
}
