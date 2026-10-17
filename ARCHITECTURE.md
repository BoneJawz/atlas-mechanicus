# Atlas Mechanicus Architecture

## Current Scope

Atlas Mechanicus is currently focused only on the personal-assistant and scheduling component.

Future agent concepts such as teacher, aerospace engineer, and researcher are intentionally out of scope.

## Core Design Principle

Atlas should minimize the amount of information the user must enter while still maintaining enough structured information to make intelligent scheduling decisions.

Quick capture should be easy.

The internal task representation may contain significantly more information than the user manually provides.

## Initial Domain Objects

Planned initial objects:

- Task
- Event
- Availability
- ScheduleBlock
- DayState

The first object to design is `Task`.

No scheduling implementation has been approved yet.