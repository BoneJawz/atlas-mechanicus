# Atlas Mechanicus Roadmap

## Phase 1 — Core Domain Model

1. Define `Task` and shared domain types
2. Define recurring weekly availability
3. Define `ScheduleBlock` and `DayState`

## Phase 2 — Persistence and Terminal Workflow

1. Persist tasks and weekly availability locally
2. Support task creation, listing, editing, and removal in the terminal

## Phase 3 — Weekly Calendar Scheduling

1. Represent task deadlines as calendar dates — current
2. Let the user configure an IANA time zone and global unavailable periods and optional recurring weekly hard-allowed/hard-forbidden association windows — current
3. Generate a Monday-through-Sunday schedule with the independent weekly optimizer — current
4. Maximize the number of fully scheduled tasks; keep each task within one work period — current
5. Enter and persist fixed event intervals; report quota credit for associated events — current
6. Define activity associations and weekly quotas; link tasks and events and report quota progress — current
7. Resolve association windows before search; tasks without policy remain globally schedulable — current
8. Schedule date-specific flexible events within strict windows on a 30-minute start grid, then maximize task completion — current

Enforcing quota targets through generated or splittable work sessions, recurring flexible events, one-off unavailable dates, task splitting, external calendar integrations, and human workload optimization remain later work.

## Phase 4 — Human Workload Model

TBD

## Phase 5 — Specialist Domains

1. Separate Atlas Core modules from specialist-owned modules — current
2. Define and persist Personal Trainer workout records and training metrics — current
3. Pass relevant scheduled gym-session context to Personal Trainer as a read-only input
4. Define Chef-owned food and nutrition records
