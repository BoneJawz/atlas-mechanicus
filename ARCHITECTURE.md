# Atlas Mechanicus Architecture

## Current Scope

Atlas Mechanicus is being organized into shared Atlas Core capabilities and
domain-specific specialists. The current specialists are the Personal
Assistant workflow and Personal Trainer; a Chef specialist is a future
capability.

## Source Boundaries

- `src/atlas_core/` owns shared tasks, calendar events, availability,
  scheduling, and their persistence.
- `src/specialists/personal_trainer/` owns workout-specific records such as
  exercises, sets, repetitions, rest periods, and training measurements.
- `PersonalTrainerStore` persists those records separately from Atlas Core's
  task and planning store.
- `src/terminal.rs` is the current user interface. It calls the core and
  specialist interfaces and does not own their domain rules.

Atlas Core owns the shared fact that time is reserved for a gym session. The
Personal Trainer owns the details of what happens during that session. A
specialist may receive read-only calendar context through explicit inputs; it
does not directly own or mutate shared calendar data. Workout data should have
its own persistence boundary rather than being added to the task store.
The initial trainer model records completed sessions. Exercise sets record
repetitions, optional load in pounds or kilograms, and optional rest after the
set. Session metrics initially include body mass and heart rate. Routine
templates and links to specific scheduled-event identities are deferred.

Future specialist concepts such as teacher, aerospace engineer, and researcher
are intentionally out of scope until their domains are defined.

## Core Design Principle

Atlas should minimize the amount of information the user must enter while still maintaining enough structured information to make intelligent scheduling decisions.

Quick capture should be easy.

The internal task representation may contain significantly more information than the user manually provides.

### Multi-Agent Coordination and Conflict Resolution

Atlas Mechanicus will support overlapping agent capabilities while maintaining explicit ownership of shared resources.

Agents may independently generate recommendations, estimates, and plans. However, an agent's expertise does not automatically grant authority to modify shared system state.

Each shared resource will have a designated authoritative service or owner. Agents will submit structured proposals for changes outside their authority.

Atlas Core will coordinate proposal validation, permission checks, conflict detection, and escalation. Domain-specific services will remain responsible for executing authorized changes.

Conflicting recommendations will be evaluated using their assumptions, evidence, uncertainty, relevant constraints, and user preferences. The system will not automatically average conflicting estimates or allow one specialist to override another solely because of its identity.

When conflicts cannot be resolved reliably, or when a resolution would significantly alter user commitments or preferences, Atlas will request user confirmation.

All accepted changes should be traceable to their source, rationale, and approval history.

This coordination model is a future architectural requirement and is not part of the initial Task domain-model milestone.

## Initial Domain Objects

Planned initial objects:

- Task
- Event
- Availability
- ScheduleBlock
- DayState

The first object to design is `Task`.

The first scheduling slice will be a deterministic Monday-through-Sunday plan
based on task estimates, calendar-date deadlines, and recurring weekly
global availability and optional association policies supplied by the user. Deadlines are due
dates in the configured time zone; time-of-day deadline cutoffs are deferred.
`Association` contains only a stable ID and user-defined name. Its optional
`AssociationPolicy` is stored separately and may define recurring hard-allowed
and hard-forbidden windows. Allowed windows are combined as a union; forbidden
windows are subtracted. No allowed windows means the association adds no
restriction. Tasks may omit an association and still use global availability.
Periods use local wall-clock time in the configured IANA time zone, are
normalized into merged weekday ranges, and split overnight at local midnight.
Windows are start-inclusive and end-exclusive; full-day periods are explicit.
Fixed events block all associations. One-off exceptions are deferred.

The weekly optimizer is an independent component. It accepts task data,
global availability, association policies, fixed events, and a Monday week start, then returns a
plan without reading storage or changing tasks. Fixed events reserve exact
date-time intervals. Tasks and events each reference one user-defined activity
association, and weekly quotas reference an association. Associated event
time and scheduled task estimates contribute to the matching quota progress.
This keeps categories such as class or personal separate from quota targets
while allowing work or research associations to have quotas. Events,
associations, policies, quotas, and fixed events are entered in the terminal
and persisted with local planning data. Association windows are resolved
before the branch-and-bound search; the search receives usable intervals and
does not depend on association names. Overlapping fixed events make the input
infeasible.

`FlexibleEvent` is a date-specific scheduling input with an absolute time
window, a duration in 30-minute increments, and an optional association. Its
start must fall on a local half-hour boundary and its full duration must fit
inside the entered window, global availability, and any association policy.
The optimizer first maximizes the number of flexible events it can place, then
maximizes the number of fully scheduled tasks. An event that cannot be placed
is reported separately; it does not make the whole weekly plan infeasible.
Selected flexible events block all associations and contribute their duration
to an associated quota.

The branch-and-bound search keeps each task within one indivisible work period
and maximizes the number of fully scheduled tasks. Hard deadlines constrain
placements; soft deadlines are preferences. Free time is treated as eligible
calendar time only, not as a claim of cognitive capacity. The result
distinguishes tasks that cannot fit on their own from tasks left out because
they conflict with the selected plan. Work-quota targets and splittable work
requirements remain later increments.

## Shared Task Domain Boundary

Projects belong to Atlas Core and reference one association. Tasks may link to
one project within their association or stay ungrouped. Projects have an optional
whole-number weekly percentage cap (0 through 100); blank means uncapped.
The denominator is the association's usable time in the full local week after
global unavailability, allowed/forbidden association windows, and fixed events.
Selected flexible events still block task placement but do not change this
denominator. Only project-linked task time consumes a project cap. Caps neither
reserve time nor force allocation; their sum may exceed 100 percent. Task search
uses creation time and then UUID for deterministic ties, while preserving the
existing flexible-event-first, maximum-task-count objective and hard deadline
constraints. Projects and task links are stored in planning JSON version 10;
versions 1 through 9 remain readable with no project links.

`Task` describes accepted work and its constraints. It is independent of the
Personal Assistant and any specialist agent. It does not contain scheduling
assignments, agent identity, recommendations, or orchestration state.

Future provenance records should identify the task by `TaskId` and identify the
affected field, such as `estimated_duration`. A proposal and its source,
rationale, and approval history belong in a separate record. The value in
`Task` represents the accepted value, not an agent's unaccepted estimate.

Future parent/subtask and dependency relationships should refer to `TaskId`;
they should not embed recursive `Task` values. Scheduled start times and
schedule blocks belong in separate scheduling types.
