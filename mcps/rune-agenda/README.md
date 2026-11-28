# rune-agenda

A local calendar and task list. Configure `agenda_database` (or
`RUNE_AGENDA_DATABASE`) with the absolute path to a dedicated SQLite file in an
existing directory. The first calendar event or task creates the database.

| Tool | Purpose |
| --- | --- |
| `calendar_events` | List events that overlap a proposed time window |
| `calendar_event_create` | Save an event if the proposed time is free |
| `calendar_event_reschedule` | Move an event by ID if the proposed time is free |
| `tasks_todo` | List open tasks, with an option to include completed tasks |
| `todo_create` | Add a task with an optional due timestamp |
| `todo_complete` | Complete a task by ID |

Calendar tools accept RFC 3339 timestamps with a UTC offset and up to
millisecond precision. Results use UTC. An event ending at the proposed start
doesn't overlap. A write that conflicts returns `outcome: "conflict"` and the
overlapping events. Submit a new time window to retry. Lists and conflict
results show up to 100 items and flag truncation.
