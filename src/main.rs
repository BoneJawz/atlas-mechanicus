use std::io::{self, Write};
use std::time::Duration;

use atlas_mechanicus::domain::{
    CommitmentLevel, DailyTimeRange, Deadline, DeadlineKind, Task, TaskId, TaskStatus, Weekday,
    WeeklyAvailability,
};
use atlas_mechanicus::optimizer::{UnscheduledReason, WeeklyOptimizer};
use atlas_mechanicus::storage::TaskStore;
use chrono::{Datelike, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;

fn main() -> io::Result<()> {
    let mut store = open_store()?;

    loop {
        println!("\nAtlas Mechanicus");
        println!("Welcome. Choose an action:");
        println!("  1) Add a task");
        println!("  2) List tasks");
        println!("  3) Edit a task");
        println!("  4) Remove a task");
        println!("  5) Manage weekly unavailable times");
        println!("  6) Optimize this week");
        println!("  0) Exit");
        println!("Task file: {}", store.path().display());

        let choice = match prompt("Selection: ") {
            Ok(choice) => choice,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error),
        };

        let result = match choice.trim() {
            "1" => add_task(&mut store),
            "2" => {
                list_tasks(&store);
                Ok(())
            }
            "3" => edit_task(&mut store),
            "4" => remove_task(&mut store),
            "5" => manage_availability(&mut store),
            "6" => {
                show_weekly_plan(&store);
                Ok(())
            }
            "0" | "q" | "quit" => break,
            _ => {
                println!("Choose 1, 2, 3, 4, 5, 6, or 0.");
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

fn show_weekly_plan(store: &TaskStore) {
    let availability = store.weekly_availability();
    let local_today = Utc::now()
        .with_timezone(&availability.time_zone())
        .date_naive();
    let week_start = local_today
        - chrono::Duration::days(i64::from(local_today.weekday().num_days_from_monday()));
    let plan = match WeeklyOptimizer.optimize(store.list_tasks(), availability, week_start) {
        Ok(plan) => plan,
        Err(error) => {
            println!("Could not create a weekly plan: {error}");
            return;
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
    if !plan.unscheduled().is_empty() {
        println!("Unscheduled or excluded tasks:");
        for item in plan.unscheduled() {
            println!("  {}: {}", item.title(), unscheduled_reason(item.reason()));
        }
    }
}

fn unscheduled_reason(reason: UnscheduledReason) -> &'static str {
    match reason {
        UnscheduledReason::NoEstimate => "no estimated duration is available",
        UnscheduledReason::AlreadyCompleted => "already completed",
        UnscheduledReason::Cancelled => "cancelled",
        UnscheduledReason::CannotFitWithinWeekAndHardDeadline => {
            "cannot fit in available time within the week and hard deadline"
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

    let mut task = Task::new(title).map_err(task_error)?;
    task.set_importance(importance).map_err(task_error)?;
    task.set_commitment(commitment);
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
        show_availability(store.weekly_availability());
        println!("  1) Add unavailable period");
        println!("  2) Remove unavailable period");
        println!("  3) Change time zone");
        println!("  0) Back to main menu");
        match prompt("Selection: ")?.trim() {
            "1" => add_unavailable_period(store)?,
            "2" => remove_unavailable_period(store)?,
            "3" => change_time_zone(store)?,
            "0" | "" => return Ok(()),
            _ => println!("Choose 1, 2, 3, or 0."),
        }
    }
}

fn show_availability(availability: &WeeklyAvailability) {
    println!(
        "\nWeekly unavailable periods ({})",
        availability.time_zone()
    );
    for day in Weekday::ALL {
        let ranges = availability.unavailable_on(day);
        if ranges.is_empty() {
            println!("  {day:?}: available all day");
        } else {
            let formatted = ranges
                .iter()
                .map(format_daily_range)
                .collect::<Vec<_>>()
                .join("; ");
            println!("  {day:?}: {formatted}");
        }
    }
}

fn format_daily_range(range: &DailyTimeRange) -> String {
    format!(
        "{}–{}",
        range.start_time().format("%H:%M"),
        range.end_time().format("%H:%M")
    )
}

fn add_unavailable_period(store: &mut TaskStore) -> io::Result<()> {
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
    println!("Unavailable period saved.");
    Ok(())
}

fn remove_unavailable_period(store: &mut TaskStore) -> io::Result<()> {
    if Weekday::ALL
        .iter()
        .all(|day| store.weekly_availability().unavailable_on(*day).is_empty())
    {
        println!("There are no unavailable periods to remove.");
        return Ok(());
    }

    show_availability(store.weekly_availability());
    let weekday = read_weekday()?;
    let periods = store.weekly_availability().unavailable_on(weekday);
    if periods.is_empty() {
        println!("There are no unavailable periods on {weekday:?}.");
        return Ok(());
    }
    for (index, range) in periods.iter().enumerate() {
        println!("  {}. {}", index + 1, format_daily_range(range));
    }
    let index = loop {
        let input = prompt("Range number to remove (blank cancels): ")?;
        if input.trim().is_empty() {
            return Ok(());
        }
        match input.trim().parse::<usize>() {
            Ok(number) if (1..=periods.len()).contains(&number) => break number - 1,
            _ => println!("Enter one of the listed range numbers."),
        }
    };

    let mut availability = store.weekly_availability().clone();
    availability.remove_unavailable_period(weekday, index);
    store.set_weekly_availability(availability)?;
    println!("Unavailable period removed.");
    Ok(())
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
