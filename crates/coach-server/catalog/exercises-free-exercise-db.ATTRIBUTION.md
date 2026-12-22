# free-exercise-db: provenance and licence

`exercises-free-exercise-db.json` is an unmodified copy of `dist/exercises.json` from
free-exercise-db by yuhonas.

- Repository: https://github.com/yuhonas/free-exercise-db
- Pinned commit: `f00c92c7dcf1216a928a52c3706c7ce8e2f71ed5` (27 Sep 2026)
- Source file: https://raw.githubusercontent.com/yuhonas/free-exercise-db/f00c92c7dcf1216a928a52c3706c7ce8e2f71ed5/dist/exercises.json
- SHA-256 of the file (LF line endings): `5bb747e3fc658f095a60dcbf6d53c96627acdcc6ffb6fffde86f7e26995d40bf`
- Exercises: 876
- Licence: The Unlicense (public domain dedication), copied below. No attribution is required;
  we keep this note and show the source on each exercise anyway.

The upstream data derives from https://github.com/wrkout/exercises.json. The original source of
the photos is not documented upstream.

## Images

Images are **not** committed. The server fetches `exercises/<path>` from the pinned commit,

    https://raw.githubusercontent.com/yuhonas/free-exercise-db/f00c92c7dcf1216a928a52c3706c7ce8e2f71ed5/exercises/<path>

on first request and caches it under `<media dir>/exercise-images/<path>`. When the image is
not cached and the fetch fails (for example offline), the API answers 404 and the app shows
the body map instead.

To move to a newer upstream commit, replace the JSON, update the SHA in this note and in
`UPSTREAM_COMMIT` in `src/exercises/free_exercise_db.rs`, then clear `exercise-images/`.

## Normalisation

`src/exercises/free_exercise_db.rs` maps the upstream values to our model:

- Muscles map to body-map areas with the table in the design research (§1.6). `shoulders`
  becomes back-deltoids for rear-delt, reverse-fly, face-pull, row and external-rotation work
  and front-deltoids otherwise. `abdominals` adds obliques for twisting and side-bending work.
  `neck` is explicitly unmapped because the body map draws the neck as silhouette only.
- `equipment: null` (77 rows, nearly all stretches and drills) is treated as body only.
  Bench, pull-up bar and squat rack are inferred from the exercise name.
- Exercises with our own 3D clips are listed in `exercise-clips.json` by exercise id; the clip
  stays the preferred media.

## wger (not imported yet)

wger data is licensed per entry (mostly CC-BY-SA 4.0, with a named author). Do not commit it
here. When imported, load it at runtime into the owner's SQLite database (tables declared in
`src/schema.rs`), one row per exercise and one per image or video, each with its own
`license`, `license_url`, `license_author` and `source_url` columns copied from the wger API
(`license`, `license_author`, `author_history`). The API's per-exercise `source` object already
has `license`, `licenseUrl` and `attribution` fields, so those rows fill it directly and the UI
shows the author next to the exercise and next to each image.

## The Unlicense

This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or
distribute this software, either in source code form or as a compiled
binary, for any purpose, commercial or non-commercial, and by any
means.

In jurisdictions that recognize copyright laws, the author or authors
of this software dedicate any and all copyright interest in the
software to the public domain. We make this dedication for the benefit
of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of
relinquishment in perpetuity of all present and future rights to this
software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <https://unlicense.org>
