# Atlas Mechanicus

## Project Purpose

Atlas Mechanicus is a human-aware personal planning and workload management system.

Its purpose is to reduce the user's cognitive burden associated with:

- tasks
- deadlines
- reminders
- events
- prioritization
- scheduling
- workload management
- daily replanning

The system should eventually account for human factors such as:

- cognitive workload
- task difficulty
- context switching
- fatigue
- recovery needs
- procrastination patterns
- sustainable workload
- estimated vs actual task duration

## Development Philosophy

Start simple and deterministic.

Do not introduce machine learning, neural networks, LLMs, calendar integrations, background services, or complex user interfaces unless explicitly requested.

The first goal is to build a reliable scheduling and task-management core.

Prefer clear, strongly typed Rust code over abstraction-heavy designs.

## Important Concepts

Atlas Mechanicus will eventually distinguish between:

- hard deadlines
- soft deadlines
- optional tasks

Urgency should eventually be computed from available time, remaining work, and constraints rather than entered manually.

Importance and urgency are separate concepts.

Free calendar time should not automatically be treated as available cognitive capacity.

The scheduler should eventually consider human workload and recovery in addition to time constraints.

## Coding Guidelines

- Keep modules small and focused.
- Prefer enums and strongly typed structs over string-based state.
- Avoid unnecessary dependencies.
- Write unit tests for behavioral rules.
- Run `cargo fmt`, `cargo clippy`, and `cargo test` after meaningful changes.
- Do not silently redesign the architecture.
- If a design decision is not specified, explain the ambiguity before making a significant architectural choice.
- Do not implement features outside the current milestone.

## Current Milestone

Define the core domain model.

Do not implement scheduling yet.

The first domain object to design will be `Task`.