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

- required and optional commitment levels
- hard and soft deadline kinds

Commitment and deadline kind are separate; either commitment level may have a deadline.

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

Separate shared Atlas Core capabilities from specialist-owned domains, and
begin the Personal Trainer's workout record model.

- Shared task, calendar, scheduling, and core persistence modules live under `src/atlas_core/`.
- Specialist-specific records live under `src/specialists/<specialist>/` and do not depend on the terminal interface.
- Atlas Core owns schedule facts; Personal Trainer owns workout details. Use explicit read-only inputs for shared context rather than direct cross-module mutation.
- Keep workout records in a specialist-owned persistence boundary; do not mix them into task storage.
- Keep existing planning behavior intact while establishing the new module boundaries.

The weekly optimizer and its planning inputs remain part of Atlas Core.

- Projects group tasks within one association and may set a weekly percentage cap of that association's usable time. Caps are maximums, not reservations. Unavailable periods, association windows, and fixed events define the denominator before task and flexible-event placement.
- Task ordering currently uses created_at ascending, then UUID; importance and deadline priority do not affect ordering. Hard deadlines remain placement constraints.

- Task deadlines are calendar dates with hard or soft kinds.
- Users can configure recurring weekly hard-allowed and hard-forbidden windows per user-defined association in one IANA time zone.
- Store and display periods as sorted, merged daily ranges; split overnight input at local midnight. An empty allowed-window set means unrestricted by association policy; forbidden periods are subtracted. Global unavailable periods still apply.
- Keep the existing simple terminal interface and local JSON persistence.
- Users can add and remove date-specific fixed events in the terminal and associate them with a user-defined activity association.
- Users can define date-specific flexible events with a strict time window and a duration in 30-minute increments; the optimizer chooses local half-hour start times.
- Preserve existing saved tasks when changing the storage format.
- The weekly optimizer accepts task, availability, and week data as inputs, keeps tasks indivisible, prioritizes placing flexible events, then maximizes the number of fully scheduled tasks.
- Users define activity associations and weekly quotas; tasks and events can each link to one association.
- Tasks may have no association or one primary association; association policy is optional. Fixed events block every association.
- Flexible events may have no association or one association; their windows obey global availability and the selected association policy, and scheduled intervals block all other work.
- Report tasks that cannot fit individually separately from tasks left out by conflicts with the selected plan.
- Report quota progress using associated fixed- and scheduled flexible-event time and scheduled task estimates; quota targets do not yet create schedulable work.
- Prioritize the number of flexible events placed, then maximize fully scheduled task count; report events that cannot fit or conflict with other selected flexible events.
- Personal Trainer records completed workouts with exercises, sets, repetitions, optional load in pounds or kilograms, rest, body mass, and heart rate; keep its data in a separate specialist-owned store.

Do not add agent orchestration, calendar integrations, one-off availability exceptions, recurring flexible events, task splitting, or human workload optimization in this milestone.
