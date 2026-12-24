# Annotations

[Back to the README](../README.md)

Annotations let you point at a part of the page and tell an AI agent what to change.

1. Press the Annotate button in the bar. Move the pointer over the page: the element under it is outlined.
2. Click an element, write a note, and save it. Press Escape to stop.
3. A numbered marker shows on the element. Click it to edit the note, resolve it or delete it. The Annotations tab lists every note.

Each note keeps the element's selector, the front-end component that drew it, the page or view file, and the record of the page.

## Commands

`debugbar:annotations` prints the pending notes as markdown for an AI agent. Add `--all` to include the resolved notes. `debugbar:annotations:resolve` takes an annotation ID, or `all`. `debugbar:annotations:watch` keeps running and prints each new note as soon as it is saved. `--interval 5` reads the notes every 5 seconds instead of every second.

## Storage

Annotations need a storage that keeps them: `file`, `database`, `sqlite`, `redis` or `memory`. Clearing the history keeps them. A custom `Storage` turns them on when its `annotation_store` returns an `AnnotationStore`.

## Skill file

`debugbar:skills` prints a skill file that teaches an AI agent these commands. Save it where your agent reads skills, for example `.claude/skills/laravel-rust-debugbar/SKILL.md`.
