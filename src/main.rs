use std::io::{self, Write};
use std::time::{Duration, SystemTime};

use atlas_mechanicus::domain::{DeadlineType, Importance, Task, TaskId};
use atlas_mechanicus::storage::TaskStore;

fn main() -> io::Result<()> {
    println!("Atlas Mechanicus — task entry demo");
    println!("Deadlines are entered as hours from now in this first CLI.\n");

    let mut store = open_store()?;
    println!("Task file: {}", store.path().display());
    if store.tasks().is_empty() {
        println!("No saved tasks yet.\n");
    } else {
        println!("Saved tasks:");
        for task in store.tasks() {
            println!(
                "  {} — {} ({:?})",
                task.id().value(),
                task.title(),
                task.status()
            );
        }
        println!();
    }

    loop {
        match create_task(store.next_id()) {
            Ok(task) => {
                store.insert(task.clone())?;
                println!("\nTask created and saved:\n{task:#?}\n");
            }
            Err(error) => println!("Could not create task: {error}\n"),
        }

        if !prompt("Create another task? [y/N]: ")?.eq_ignore_ascii_case("y") {
            break;
        }
        println!();
    }

    Ok(())
}

fn open_store() -> io::Result<TaskStore> {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => TaskStore::open_default(),
        Some(flag) if flag == "--data" => {
            let path = args.next().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Usage: cargo run -- --data <path>",
                )
            })?;
            if args.next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Usage: cargo run -- --data <path>",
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

fn create_task(id: TaskId) -> Result<Task, String> {
    let title = prompt("Title: ").map_err(io_error)?;
    let description = prompt("Description (optional): ").map_err(io_error)?;
    let importance = read_importance().map_err(io_error)?;
    let deadline_type = read_deadline_type().map_err(io_error)?;
    let deadline = match deadline_type {
        DeadlineType::Optional => None,
        DeadlineType::Hard | DeadlineType::Soft => {
            let hours = read_positive_number("Deadline in hours from now: ").map_err(io_error)?;
            let seconds = hours
                .checked_mul(60 * 60)
                .ok_or_else(|| "That deadline is too far in the future.".to_owned())?;
            Some(
                SystemTime::now()
                    .checked_add(Duration::from_secs(seconds))
                    .ok_or_else(|| {
                        "That deadline is outside the supported time range.".to_owned()
                    })?,
            )
        }
    };

    let mut task = Task::new(id, title, deadline_type, deadline)
        .map_err(|error| format!("{error:?}"))?
        .with_importance(importance);

    if !description.trim().is_empty() {
        task.set_description(Some(description));
    }

    let estimate = prompt("Estimated work in minutes (optional): ").map_err(io_error)?;
    if !estimate.trim().is_empty() {
        let minutes = estimate
            .trim()
            .parse::<u64>()
            .map_err(|_| "Enter a positive whole number of minutes.".to_owned())?;
        if minutes == 0 {
            return Err("Estimated duration must be greater than zero.".to_owned());
        }
        let seconds = minutes
            .checked_mul(60)
            .ok_or_else(|| "That estimated duration is too large.".to_owned())?;
        task.set_estimated_duration(Some(Duration::from_secs(seconds)))
            .map_err(|error| format!("{error:?}"))?;
    }

    Ok(task)
}

fn read_importance() -> io::Result<Importance> {
    loop {
        let input =
            prompt("Importance [1 very low, 2 low, 3 normal, 4 high, 5 critical] (default 3): ")?;
        let importance = match input.trim() {
            "" | "3" => Some(Importance::Normal),
            "1" => Some(Importance::VeryLow),
            "2" => Some(Importance::Low),
            "4" => Some(Importance::High),
            "5" => Some(Importance::Critical),
            _ => None,
        };
        if let Some(importance) = importance {
            return Ok(importance);
        }
        println!("Enter a number from 1 to 5.");
    }
}

fn read_deadline_type() -> io::Result<DeadlineType> {
    loop {
        let input = prompt("Deadline type [h]ard, [s]oft, [o]ptional: ")?;
        match input.trim().to_ascii_lowercase().as_str() {
            "h" | "hard" => return Ok(DeadlineType::Hard),
            "s" | "soft" => return Ok(DeadlineType::Soft),
            "o" | "optional" => return Ok(DeadlineType::Optional),
            _ => println!("Choose hard, soft, or optional."),
        }
    }
}

fn read_positive_number(prompt_text: &str) -> io::Result<u64> {
    loop {
        let input = prompt(prompt_text)?;
        match input.trim().parse::<u64>() {
            Ok(value) if value > 0 => return Ok(value),
            _ => println!("Enter a positive whole number."),
        }
    }
}

fn prompt(message: &str) -> io::Result<String> {
    print!("{message}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim_end().to_owned())
}

fn io_error(error: io::Error) -> String {
    error.to_string()
}
