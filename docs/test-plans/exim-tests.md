# Export/Import - Test Inventory

Binding per `docs/CLAUDE.md` §Testing (Test-First Protocol).
Enforced by `scripts/check-test-inventory.sh` (wired into `npm run check:all`).

The `file::function` rows below are machine-checked: the script greps each
named test file for the listed function/`it(` name. Any missing test blocks
the PR.

Covers the v006 heal + export filter + import normalization for the
empty-string `article_id` audit-entry data-hygiene bug, plus the
`full_text_ai_summary` JSON-blob round-trip fix. See the critique + revised
plan in `.worktrees/exim1.md` and the v006 migration doc comment in
`src-tauri/src/db/migrations/v006_audit_metadata_edit.rs` for the audit bug
background.

## Export/import round-trip (`export::project`)

| Test identifier | Assertion |
|---|---|
| `src-tauri/tests/export/project_backup_test.rs::export_drops_genuine_orphan_audit_entry` | Export filter drops rows whose `article_id` references a non-existent article (defense-in-depth for orphans created while FK was off) |
| `src-tauri/tests/export/project_backup_test.rs::export_preserves_null_and_empty_string_system_entries` | Export filter preserves system-level rows in BOTH shapes: `article_id IS NULL` (modern `log_error`) and `article_id = ''` (historical; normalized to NULL by v006 on next migration) |
| `src-tauri/tests/export/project_backup_test.rs::import_normalizes_empty_string_article_id_to_null` | Import path coerces `"articleId": ""` -> SQL NULL so the restored row doesn't violate the FK constraint; row is preserved, not dropped |

## LLM config preservation (`export::project` + `commands::export_cmd`)

Import Backup and Start New Project keep a locally defined LLM connection
(the backup carries no secret; overwriting would strand a keyless config).

| Test identifier | Assertion |
|---|---|
| `src-tauri/tests/export/project_backup_test.rs::import_keeps_locally_defined_llm_config` | A usable local row (provider + key blob + custom tuning) survives the import verbatim; the backup triple does NOT overwrite it |
| `src-tauri/tests/export/project_backup_test.rs::import_restores_backup_llm_config_when_local_not_usable` | With no usable local connection (`has_config` false), the backup's provider/endpoint/model triple restores with default tuning |
| `src-tauri/tests/export/reset_project_test.rs::reset_preserve_llm_config_keeps_row_verbatim` | `reset_project_inner(conn, true)` (Start New Project) round-trips the whole `llm_config` row - provider, encrypted key blob, tuning - across the schema rebuild |
| `src-tauri/tests/export/reset_project_test.rs::reset_preserve_llm_config_without_row_is_noop` | Preserving with no existing row never fabricates one |
| `src-tauri/tests/export/reset_project_test.rs::reset_wipes_llm_config_when_not_preserved` | `reset_project_inner(conn, false)` (Delete All Data) still wipes `llm_config` |

## `full_text_ai_summary` round-trip (`export::project`)

`serialize_table` parses TEXT as JSON first, so the always-JSON AI summary
blob exports as a nested JSON object. The import path re-serializes that
object back to text instead of reading the field as a string.

| Test identifier | Assertion |
|---|---|
| `src-tauri/tests/export/project_backup_test.rs::export_import_preserves_full_text_ai_summary_json_blob` | A realistic schema_version: 2 blob seeded via `article_repo::set_ai_summary` survives export -> import semantically intact (was silently dropped to NULL because `get_str_field`'s `.as_str()` yields None for JSON objects) |
| `src-tauri/tests/export/project_backup_test.rs::import_full_text_ai_summary_string_shape_passthrough` | Backups that carry the column as a plain JSON string (old/hand-edited) pass through byte-identically |

## Scalar-TEXT round-trip (`export::project`, GitHub issue #4)

`serialize_table` parses TEXT as JSON first, so Bango <= 3.5.4 backups carry
purely numeric/boolean TEXT values (tag names like `2020`, `volume` like `30`)
as bare JSON scalars.
`.as_str()` cannot read those back: numeric tag names all imported as `""` and
collided on `tags.name` UNIQUE (`UNIQUE constraint failed: tags.name`),
aborting the restore of otherwise-clean backups.
The fix is two-layered:
export keeps the JSON parse only for Object/Array (blob/array columns) while
scalar TEXT stays a JSON string, and import coerces JSON Number/Bool scalars
back to text via `value_as_text` (`get_str` / `get_str_field` / audit
`details`) so existing 3.5.4 backups restore.

| Test identifier | Assertion |
|---|---|
| `src-tauri/tests/export/project_backup_test.rs::export_import_round_trips_numeric_tag_names` | Tags named `2020`/`2021` (+ one normal tag + `article_tags` links) export with names as JSON strings and restore into a fresh DB with names + links intact (before the fix: the exact issue-#4 `UNIQUE constraint failed: tags.name` crash) |
| `src-tauri/tests/export/project_backup_test.rs::import_numeric_tag_names_from_v3_backup` | A backup in the legacy emitted shape (`"name": 2020` bare JSON numbers/booleans, specVersion 3.0 - existing 3.5.4 backups) imports successfully; names coerce back to `"2020"`/`"2021"`/`"true"` and numeric audit `details` (`404`) coerce back to text instead of NULL |
| `src-tauri/tests/export/project_backup_test.rs::export_import_preserves_numeric_text_fields` | Article + reference-paper numeric TEXT fields (`volume`/`issue`/`start_page`/`end_page`) survive export -> import intact (were silently NULL because the JSON-first parse emitted them as bare numbers) |

## Migration heal (`db::migrations::v006`)

| Test identifier | Assertion |
|---|---|
| `src-tauri/tests/db/migration_recovery_test.rs::v006_heals_empty_string_article_id_to_null` | v006 rebuild heals historical `article_id = ''` rows to NULL before the orphan DELETE + INSERT...SELECT (which would otherwise crash with FOREIGN KEY constraint failed) |