//! Integration tests for project backup export/import round-trip.
//! Verifies all tables survive serialize → deserialize correctly.

use bango_lib::db::app_settings_repo;
use bango_lib::db::article_repo;
use bango_lib::db::audit_repo;
use bango_lib::db::connection::create_connection;
use bango_lib::db::migration::run_migrations;
use bango_lib::export::project::{export_project, import_project};
use bango_lib::models::article::NewArticle;
use rusqlite::params;

fn setup_db() -> rusqlite::Connection {
    let conn = create_connection().expect("Failed to create connection");
    run_migrations(&conn).expect("Failed to run migrations");
    conn
}

fn new_article(title: &str) -> NewArticle {
    NewArticle { title: title.to_string(), ..Default::default() }
}

/// Count rows in a table.
fn count_rows(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |row| row.get(0)).unwrap_or(0)
}

/// Seed all core tables with one row each (non-biblio).
fn seed_core_data(conn: &rusqlite::Connection) {
    // Research aim
    conn.execute(
        "INSERT INTO research_aims (id, text, created_at) VALUES ('aim-1', 'Test aim', '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed aim");

    // Criterion
    conn.execute(
        "INSERT INTO criteria (id, type, text, priority, created_at) VALUES ('crit-1', 'inclusion', 'Must be relevant', 'high', '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed criterion");

    // Tags & labels (with user-chosen colors so the round-trip test exercises
    // the `color` column - the bug this test guards against is the import path
    // omitting `color` from the INSERT, which silently drops it to NULL).
    conn.execute(
        "INSERT INTO tags (id, name, source, color) VALUES ('tag-1', 'ml', 'ai_suggested', '#ff0000')",
        [],
    )
    .expect("seed tag");
    conn.execute(
        "INSERT INTO labels (id, name, source, color) VALUES ('lbl-1', 'priority', 'ai_generated', '#00ff00')",
        [],
    )
    .expect("seed label");

    // Article
    let a =
        article_repo::insert_article(conn, &new_article("Test Article")).expect("insert article");
    article_repo::move_to_working(conn, &a.id).expect("move to working");

    // Article tags & labels
    conn.execute(
        "INSERT INTO article_tags (article_id, tag_id) VALUES (?1, 'tag-1')",
        params![a.id],
    )
    .expect("seed article_tag");
    conn.execute(
        "INSERT INTO article_labels (article_id, label_id) VALUES (?1, 'lbl-1')",
        params![a.id],
    )
    .expect("seed article_label");

    // Audit entry
    conn.execute(
        "INSERT INTO audit_entries (id, article_id, timestamp, action, details, source) VALUES ('aud-1', ?1, '2026-01-01T00:00:00Z', 'import', 'imported', 'system')",
        params![a.id],
    ).expect("seed audit");

    // Reference paper
    conn.execute(
        "INSERT INTO reference_papers (id, title, authors, abstract_text, match_status, created_at, updated_at) VALUES ('rp-1', 'Ref Paper', '[\"Author\"]', 'Abstract', 'unmatched', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed ref paper");

    // Article reference link
    conn.execute(
        "INSERT INTO article_reference_links (id, parent_article_id, reference_paper_id, type, created_at) VALUES ('rl-1', ?1, 'rp-1', 0, '2026-01-01T00:00:00Z')",
        params![a.id],
    ).expect("seed ref link");

    // LLM config
    conn.execute(
        "INSERT INTO llm_config (id, provider, endpoint_url, model_name, temperature, max_concurrent_requests, request_delay_ms, context_window_tokens) VALUES (1, 'openai', 'https://api.example.com', 'gpt-4', 0.2, 3, 500, 50000)",
        [],
    ).expect("seed llm config");
}

/// Seed all biblio tables with one row each.
fn seed_biblio_data(conn: &rusqlite::Connection, article_id: &str) {
    // biblio_authors
    conn.execute(
        "INSERT INTO biblio_authors (id, normalized_name, display_name, first_author_count, article_count, created_at) VALUES ('ba-1', 'smith j', 'Smith, J.', 1, 1, '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed biblio_author");

    // biblio_institutions
    conn.execute(
        "INSERT INTO biblio_institutions (id, normalized_name, country, city) VALUES ('bi-1', 'mit', 'US', 'Cambridge')",
        [],
    ).expect("seed biblio_institution");

    // biblio_article_authors
    conn.execute(
        "INSERT INTO biblio_article_authors (id, article_id, author_id, author_order, raw_name, raw_affiliation) VALUES ('baa-1', ?1, 'ba-1', 0, 'Smith J.', 'MIT')",
        params![article_id],
    ).expect("seed biblio_article_author");

    // biblio_author_affiliations
    conn.execute(
        "INSERT INTO biblio_author_affiliations (id, author_id, institution_id, article_id) VALUES ('baf-1', 'ba-1', 'bi-1', ?1)",
        params![article_id],
    ).expect("seed biblio_author_affiliation");

    // biblio_terms
    conn.execute(
        "INSERT INTO biblio_terms (id, normalized_term, raw_term, term_type, article_count, created_at) VALUES ('bt-1', 'machine learning', 'Machine Learning', 'keyword', 1, '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed biblio_term");

    // biblio_article_terms
    conn.execute(
        "INSERT INTO biblio_article_terms (id, article_id, term_id, frequency) VALUES ('bat-1', ?1, 'bt-1', 3)",
        params![article_id],
    ).expect("seed biblio_article_term");

    // biblio_network_meta
    conn.execute(
        "INSERT INTO biblio_network_meta (id, network_type, label, article_filter, params_json, node_count, edge_count, created_at) VALUES ('bnm-1', 'co_authorship', 'Test Network', NULL, NULL, 1, 0, '2026-01-01T00:00:00Z')",
        [],
    ).expect("seed biblio_network_meta");

    // biblio_network_nodes
    conn.execute(
        "INSERT INTO biblio_network_nodes (id, network_id, entity_id, label, weight, cluster, x, y) VALUES ('bnn-1', 'bnm-1', 'ba-1', 'Smith, J.', 1.0, NULL, 0.5, 0.5)",
        [],
    ).expect("seed biblio_network_node");

    // biblio_network_edges
    conn.execute(
        "INSERT INTO biblio_network_edges (id, network_id, source_id, target_id, weight) VALUES ('bne-1', 'bnm-1', 'ba-1', 'ba-1', 1.0)",
        [],
    ).expect("seed biblio_network_edge");
}

#[test]
fn test_export_import_round_trip_all_tables() {
    let conn = setup_db();
    seed_core_data(&conn);

    // Get article id for biblio seeding
    let article_id: String = conn
        .query_row("SELECT id FROM articles LIMIT 1", [], |row| row.get(0))
        .expect("get article id");
    seed_biblio_data(&conn, &article_id);

    // Record pre-export counts for every table
    let pre = [
        ("research_aims", count_rows(&conn, "research_aims")),
        ("criteria", count_rows(&conn, "criteria")),
        ("articles", count_rows(&conn, "articles")),
        ("tags", count_rows(&conn, "tags")),
        ("labels", count_rows(&conn, "labels")),
        ("article_tags", count_rows(&conn, "article_tags")),
        ("article_labels", count_rows(&conn, "article_labels")),
        ("audit_entries", count_rows(&conn, "audit_entries")),
        ("reference_papers", count_rows(&conn, "reference_papers")),
        ("article_reference_links", count_rows(&conn, "article_reference_links")),
        ("llm_config", count_rows(&conn, "llm_config")),
        ("biblio_authors", count_rows(&conn, "biblio_authors")),
        ("biblio_article_authors", count_rows(&conn, "biblio_article_authors")),
        ("biblio_institutions", count_rows(&conn, "biblio_institutions")),
        ("biblio_author_affiliations", count_rows(&conn, "biblio_author_affiliations")),
        ("biblio_terms", count_rows(&conn, "biblio_terms")),
        ("biblio_article_terms", count_rows(&conn, "biblio_article_terms")),
        ("biblio_network_meta", count_rows(&conn, "biblio_network_meta")),
        ("biblio_network_nodes", count_rows(&conn, "biblio_network_nodes")),
        ("biblio_network_edges", count_rows(&conn, "biblio_network_edges")),
    ];

    // Verify all tables were seeded
    for (table, count) in &pre {
        assert_eq!(*count, 1, "Pre-condition: {} should have 1 row, got {}", table, count);
    }

    // Export
    let json = export_project(&conn).expect("export_project failed");

    // Parse JSON to verify structure
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("JSON parse failed");
    assert_eq!(parsed["researchAims"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["criteria"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["articles"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["tags"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["labels"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["articleTags"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["articleLabels"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["auditEntries"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["referencePapers"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["articleReferenceLinks"].as_array().unwrap().len(), 1);
    // Biblio tables are NOT exported - they are dynamically regenerated by biblio_normalize.
    // The backup should emit them as empty arrays.
    assert_eq!(parsed["biblioAuthors"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioArticleAuthors"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioInstitutions"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioAuthorAffiliations"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioTerms"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioArticleTerms"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioNetworkMeta"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioNetworkNodes"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["biblioNetworkEdges"].as_array().unwrap().len(), 0);
    assert!(parsed["llmConfig"].is_object());

    // Import into a fresh database
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import_project failed");

    // Verify post-import counts: source tables should round-trip, but biblio tables
    // are not exported so they should be empty (regenerated later by biblio_normalize).
    let source_tables = [
        "research_aims",
        "criteria",
        "articles",
        "tags",
        "labels",
        "article_tags",
        "article_labels",
        "audit_entries",
        "reference_papers",
        "article_reference_links",
        "llm_config",
    ];
    for table in &source_tables {
        let post_count = count_rows(&conn2, table);
        assert_eq!(post_count, 1, "Post-import: {} should have 1 row, got {}", table, post_count);
    }

    // Tag + label colors must survive the round-trip (regression for the bug
    // where the import INSERT omitted the `color` column, silently dropping
    // the user's chosen color to NULL on restore).
    let tag_color: Option<String> = conn2
        .query_row("SELECT color FROM tags WHERE id = 'tag-1'", [], |row| row.get(0))
        .expect("query tag color");
    assert_eq!(tag_color.as_deref(), Some("#ff0000"), "tag color must round-trip");
    let label_color: Option<String> = conn2
        .query_row("SELECT color FROM labels WHERE id = 'lbl-1'", [], |row| row.get(0))
        .expect("query label color");
    assert_eq!(label_color.as_deref(), Some("#00ff00"), "label color must round-trip");

    // Biblio tables are dynamically generated - they should be empty after import.
    let biblio_tables = [
        "biblio_authors",
        "biblio_article_authors",
        "biblio_institutions",
        "biblio_author_affiliations",
        "biblio_terms",
        "biblio_article_terms",
        "biblio_network_meta",
        "biblio_network_nodes",
        "biblio_network_edges",
    ];
    for table in &biblio_tables {
        let post_count = count_rows(&conn2, table);
        assert_eq!(
            post_count, 0,
            "Post-import: {} should be empty (not exported), got {}",
            table, post_count
        );
    }
}

#[test]
fn test_import_old_backup_without_biblio_data() {
    let conn = setup_db();

    // Minimal backup JSON without any biblio fields (simulates old v3.0 backup)
    let old_backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.0.0"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null
    }"#;

    import_project(&conn, old_backup).expect("import of old backup should succeed");

    // All biblio tables should be empty (no panic, no error)
    assert_eq!(count_rows(&conn, "biblio_authors"), 0);
    assert_eq!(count_rows(&conn, "biblio_article_authors"), 0);
    assert_eq!(count_rows(&conn, "biblio_institutions"), 0);
    assert_eq!(count_rows(&conn, "biblio_author_affiliations"), 0);
    assert_eq!(count_rows(&conn, "biblio_terms"), 0);
    assert_eq!(count_rows(&conn, "biblio_article_terms"), 0);
    assert_eq!(count_rows(&conn, "biblio_network_meta"), 0);
    assert_eq!(count_rows(&conn, "biblio_network_nodes"), 0);
    assert_eq!(count_rows(&conn, "biblio_network_edges"), 0);
}

// ── LLM config preservation on import ────────────────────────────────

/// Minimal backup carrying an Anthropic llmConfig triple (no secret - the
/// backup never contains the API key).
fn backup_with_llm_config(provider: &str, endpoint: &str, model: &str) -> String {
    format!(
        r#"{{
            "metadata": {{ "specVersion": "3.0", "exportedAt": "2026-01-01T00:00:00Z", "appName": "Bango", "appVersion": "2.0.0" }},
            "researchAims": [], "criteria": [], "articles": [], "tags": [], "labels": [],
            "articleTags": [], "articleLabels": [], "auditEntries": [],
            "llmConfig": {{ "provider": "{provider}", "endpointUrl": "{endpoint}", "modelName": "{model}" }}
        }}"#
    )
}

#[test]
fn import_keeps_locally_defined_llm_config() {
    // A usable local connection (cloud provider + key blob + custom tuning)
    // is machine-local state: the backup triple must NOT overwrite it.
    let conn = setup_db();
    conn.execute(
        "INSERT INTO llm_config (id, provider, endpoint_url, api_key_encrypted, model_name, \
         temperature, skip_temperature, max_concurrent_requests, request_delay_ms, context_window_tokens) \
         VALUES (1, 'openai', 'https://api.openai.com/v1', 'opaque-key-blob', 'gpt-4o', \
         0.4, 1, 5, 250, 128000)",
        [],
    )
    .expect("seed local llm config");

    let backup =
        backup_with_llm_config("anthropic", "https://api.anthropic.com/v1", "claude-sonnet-4-5");
    import_project(&conn, &backup).expect("import should succeed");

    let (provider, key, model, delay, ctx): (String, Option<String>, String, i32, i32) = conn
        .query_row(
            "SELECT provider, api_key_encrypted, model_name, request_delay_ms, context_window_tokens FROM llm_config WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("llm_config row must survive import");

    assert_eq!(provider, "openai", "local provider wins over the backup triple");
    assert_eq!(key.as_deref(), Some("opaque-key-blob"), "key blob preserved");
    assert_eq!(model, "gpt-4o");
    assert_eq!(delay, 250, "custom tuning not reset to defaults");
    assert_eq!(ctx, 128000);
}

#[test]
fn import_restores_backup_llm_config_when_local_not_usable() {
    // An incomplete local row (cloud provider WITHOUT a key -> has_config =
    // false) is not a defined connection; the backup triple wins.
    let conn = setup_db();
    conn.execute(
        "INSERT INTO llm_config (id, provider, endpoint_url, model_name, temperature, \
         max_concurrent_requests, request_delay_ms, context_window_tokens) \
         VALUES (1, 'mistral_ai', 'https://api.mistral.ai/v1', 'mistral-small-latest', 0.2, 3, 500, 50000)",
        [],
    )
    .expect("seed incomplete local llm config");

    let backup = backup_with_llm_config("openai", "https://api.openai.com/v1", "gpt-4o-mini");
    import_project(&conn, &backup).expect("import should succeed");

    let (provider, model): (String, String) = conn
        .query_row("SELECT provider, model_name FROM llm_config WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .expect("llm_config row must exist post-import");

    assert_eq!(provider, "openai", "backup triple restores onto an unconfigured machine state");
    assert_eq!(model, "gpt-4o-mini");
}

/// Plan-A originals archive must survive a backup/restore cycle (plan §5).
/// Regression for the data-loss gap where `export_project` did not serialize
/// `article_original_content` / `article_original_chunks`.
#[test]
fn export_import_preserves_translation_originals() {
    let conn = setup_db();
    seed_core_data(&conn);
    let article_id: String = conn
        .query_row("SELECT id FROM articles LIMIT 1", [], |row| row.get(0))
        .expect("get article id");

    // Seed original content + original chunks (simulating a completed Plan-A
    // translation that rewrote the working row to English).
    conn.execute(
        "INSERT INTO article_original_content \
         (article_id, original_title, original_abstract_text, original_full_text, \
         source_language, stored_at) \
         VALUES (?1, 'Titre français', 'Résumé français détaillé.', \
         'Corps de texte français complet.', 'French', '2026-01-01T00:00:00Z')",
        params![article_id],
    )
    .expect("seed original content");
    conn.execute(
        "INSERT INTO article_original_chunks \
         (id, article_id, chunk_index, section, content, word_count) \
         VALUES (1, ?1, 0, 'Methods', 'méthodes françaises ici', 3)",
        params![article_id],
    )
    .expect("seed original chunk");

    // Export + import into a fresh DB.
    let json = export_project(&conn).expect("export");
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    // The original content row must round-trip.
    assert_eq!(count_rows(&conn2, "article_original_content"), 1, "original content must survive");
    let (orig_title, orig_lang): (String, String) = conn2
        .query_row(
            "SELECT original_title, source_language FROM article_original_content \
             WHERE article_id = ?1",
            params![article_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("query original content");
    assert_eq!(orig_title, "Titre français");
    assert_eq!(orig_lang, "French");

    // The original chunk must round-trip.
    assert_eq!(count_rows(&conn2, "article_original_chunks"), 1, "original chunks must survive");
    let chunk_content: String = conn2
        .query_row(
            "SELECT content FROM article_original_chunks WHERE article_id = ?1",
            params![article_id],
            |row| row.get(0),
        )
        .expect("query original chunk");
    assert_eq!(chunk_content, "méthodes françaises ici");
}

/// Tier 3 regression test: `import_project` must purge `article_chunks` rows.
/// Without the explicit `DELETE FROM article_chunks` in the purge sequence,
/// foreign_keys=OFF during import prevents the `ON DELETE CASCADE` on
/// `article_chunks.article_id REFERENCES articles(id)` from firing, leaving
/// orphaned chunk rows that survive the article-table wipe.
#[test]
fn import_project_clears_article_chunks() {
    // 1. Seed a DB with one article + chunk rows.
    let conn = setup_db();
    seed_core_data(&conn);
    let article_id: String = conn
        .query_row("SELECT id FROM articles LIMIT 1", [], |row| row.get(0))
        .expect("get article id");
    conn.execute(
        "INSERT INTO article_chunks (article_id, chunk_index, section, content, word_count)
         VALUES (?1, 0, 'Methods', 'sugar tax study design rct children', 6)",
        params![article_id],
    )
    .expect("seed chunk");
    conn.execute(
        "INSERT INTO article_chunks (article_id, chunk_index, section, content, word_count)
         VALUES (?1, 1, 'Results', 'effect size 0.45 ci 0.21 0.69', 7)",
        params![article_id],
    )
    .expect("seed chunk 2");
    assert_eq!(count_rows(&conn, "article_chunks"), 2, "pre: chunks seeded");

    // 2. Export (backup JSON deliberately excludes article_chunks - it is derived
    //    at attach time). Then import into a fresh DB that already has stale chunks.
    let json = export_project(&conn).expect("export");

    let conn2 = setup_db();
    // Seed conn2 with a *different* article + chunks so we verify the import
    // wipes pre-existing chunks (not just that it starts empty).
    let stale = article_repo::insert_article(&conn2, &new_article("Stale")).expect("insert stale");
    article_repo::move_to_working(&conn2, &stale.id).expect("move stale");
    conn2
        .execute(
            "INSERT INTO article_chunks (article_id, chunk_index, section, content, word_count)
             VALUES (?1, 0, 'Methods', 'stale chunk text here', 4)",
            params![stale.id],
        )
        .expect("seed stale chunk into conn2");
    assert_eq!(count_rows(&conn2, "article_chunks"), 1, "pre: stale chunk present");

    // 3. Import - should wipe article_chunks (orphaned chunks must not survive).
    import_project(&conn2, &json).expect("import");

    // 4. Assert no orphaned chunks remain.
    assert_eq!(
        count_rows(&conn2, "article_chunks"),
        0,
        "import_project must purge article_chunks (orphan-prevention)"
    );
    // And the imported article round-tripped.
    assert_eq!(count_rows(&conn2, "articles"), 1, "imported article present");
}

#[test]
fn test_export_import_preserves_article_data() {
    let conn = setup_db();

    // Insert article with rich metadata
    conn.execute(
        "INSERT INTO articles (id, sequence_id, status, title, abstract_text, authors, publication_year, doi, journal, keywords, import_source, imported_at, changed_at)
         VALUES ('art-1', 1, 'included', 'Deep Learning for NLP', 'A comprehensive survey', '[\"Smith, J.\"]', 2024, '10.1234/test', 'Nature', '[\"deep-learning\"]', 'test.ris', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    ).expect("insert article");

    let json = export_project(&conn).expect("export");

    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    // Verify article fields survived round-trip
    let (title, abstract_text, doi, journal, year): (String, String, String, String, i64) = conn2
        .query_row(
            "SELECT title, abstract_text, doi, journal, publication_year FROM articles WHERE id = 'art-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .expect("query article");

    assert_eq!(title, "Deep Learning for NLP");
    assert_eq!(abstract_text, "A comprehensive survey");
    assert_eq!(doi, "10.1234/test");
    assert_eq!(journal, "Nature");
    assert_eq!(year, 2024);
}

/// The AI summary column always holds a JSON blob (sole writer:
/// `article_repo::set_ai_summary`, fed by `merge_summary_into_blob`), so the
/// exporter's JSON-first TEXT parsing emits it as a nested JSON *object* under
/// `fullTextAiSummary`. The old import path read it via `get_str_field`
/// (`.as_str()`), which yields `None` for objects - binding NULL and silently
/// losing the LLM-generated summary on restore. Regression for that bug.
#[test]
fn export_import_preserves_full_text_ai_summary_json_blob() {
    let conn = setup_db();
    let a = article_repo::insert_article(&conn, &new_article("Summarized Article"))
        .expect("insert article");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    // Realistic schema_version: 2 blob (digest + section summaries + figures).
    // Seeded with natural key order + whitespace: the exporter re-serializes
    // through serde_json (compact, sorted keys), so the assertion compares
    // parsed values, not raw bytes.
    let blob = r#"{
        "schema_version": 2,
        "summary_150_250_words": "The study evaluates resilience in global supply chains via a survey.",
        "field": "operations management",
        "section_summaries": [
            {"section": "Methods", "summary": "Survey of 120 manufacturing firms."}
        ],
        "figures": [
            {"caption": "Fig 1. Supplier network.", "description": "A network graph of tier-1 suppliers."}
        ]
    }"#;
    article_repo::set_ai_summary(&conn, &a.id, blob).expect("seed ai summary");

    let json = export_project(&conn).expect("export");
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    let restored: Option<String> = conn2
        .query_row(
            "SELECT full_text_ai_summary FROM articles WHERE id = ?1",
            params![a.id],
            |row| row.get(0),
        )
        .expect("query restored ai summary");
    let restored = restored
        .expect("full_text_ai_summary must survive the round-trip, not silently drop to NULL");
    let restored_value: serde_json::Value =
        serde_json::from_str(&restored).expect("restored blob must parse as JSON");
    let seeded_value: serde_json::Value =
        serde_json::from_str(blob).expect("seeded blob must parse as JSON");
    assert_eq!(restored_value, seeded_value, "AI summary blob must round-trip intact");
}

/// Old or hand-edited backups may carry the column as a plain JSON string.
/// The string shape must pass through untouched (import only re-serializes
/// the object shape the current exporter emits).
#[test]
fn import_full_text_ai_summary_string_shape_passthrough() {
    let conn = setup_db();
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.0.0"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [
            {
                "id": "art-str",
                "status": "working",
                "title": "Legacy Backup Article",
                "abstractText": "Abstract of the legacy backup article.",
                "authors": ["Smith, J."],
                "keywords": [],
                "fullTextAiSummary": "{\"schema_version\": 1, \"summary_150_250_words\": \"legacy blob\"}"
            }
        ],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null
    }"#;

    import_project(&conn, backup).expect("import");

    let restored: String = conn
        .query_row("SELECT full_text_ai_summary FROM articles WHERE id = 'art-str'", [], |row| {
            row.get(0)
        })
        .expect("query restored ai summary");
    assert_eq!(
        restored, "{\"schema_version\": 1, \"summary_150_250_words\": \"legacy blob\"}",
        "string-shaped AI summary must round-trip byte-identically"
    );
}

/// System-level audit entries (article_id = NULL, details = NULL) must survive
/// a backup/restore round-trip with NULLs intact. Regression test for the bug
/// where `get_str` returned "" for JSON null, corrupting NULL → empty string.
#[test]
fn export_import_preserves_null_audit_article_id() {
    let conn = setup_db();

    // Seed an article so the FK on article-bound entries doesn't fail.
    let a = article_repo::insert_article(&conn, &new_article("Test Article")).expect("insert");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    // Create a system-level audit entry (article_id = NULL, details = NULL).
    audit_repo::log_error(&conn, "System error: LLM connection failed").expect("log_error");

    // Create an article-bound audit entry for comparison.
    audit_repo::create_entry(&conn, &a.id, "import", None, None, Some("Imported"), "system")
        .expect("create_entry");

    assert_eq!(count_rows(&conn, "audit_entries"), 2);

    // Export → import into a fresh DB.
    let json = export_project(&conn).expect("export");
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    // Both rows must survive.
    assert_eq!(count_rows(&conn2, "audit_entries"), 2);

    // The system-level row must still have article_id IS NULL (not "").
    let null_count: i64 = conn2
        .query_row("SELECT COUNT(*) FROM audit_entries WHERE article_id IS NULL", [], |row| {
            row.get(0)
        })
        .expect("count null article_id");
    assert_eq!(null_count, 1, "system-level audit entry must preserve article_id = NULL");

    // The system-level row must also have details preserved.
    let details: String = conn2
        .query_row("SELECT details FROM audit_entries WHERE article_id IS NULL", [], |row| {
            row.get(0)
        })
        .expect("query system audit details");
    assert_eq!(details, "System error: LLM connection failed");

    // The article-bound row must have the correct article_id.
    let bound_id: String = conn2
        .query_row("SELECT article_id FROM audit_entries WHERE article_id IS NOT NULL", [], |row| {
            row.get(0)
        })
        .expect("query article-bound audit");
    assert_eq!(bound_id, a.id);
}

/// Project-portable `app_settings` (screening rules, summary mode,
/// auto-translate, screening-mode params) must survive a backup → restore
/// cycle. Machine-local state (storage root, premium flag, staleness flags)
/// must NOT be exported.
#[test]
fn export_import_round_trips_portable_app_settings() {
    use bango_lib::db::app_settings_repo;

    let conn = setup_db();
    seed_core_data(&conn);

    // Seed a portable setting (the new custom screening logic).
    let custom_logic = "Inclusion 1 AND 2 must match; then consider 3 OR 4.";
    app_settings_repo::set_screening_custom_logic(&conn, custom_logic)
        .expect("set screening_custom_logic");
    // Seed another portable setting (screening mode).
    app_settings_repo::set_screening_mode(&conn, app_settings_repo::ScreeningMode::Enhanced)
        .expect("set screening_mode");
    // Seed the portable embedding backend preference (bango_local).
    app_settings_repo::set_embedding_backend(
        &conn,
        bango_lib::embedding::backend::EmbeddingBackend::BangoLocal,
    )
    .expect("set embedding_backend");
    // Seed a machine-local embedding setting that must NOT be exported.
    app_settings_repo::set_embedding_model_override(&conn, Some("text-embedding-3-large"))
        .expect("set embedding_model_override");
    // Seed a machine-local setting that must NOT be exported.
    app_settings_repo::set_setting(&conn, "storage_root", Some("/tmp/machine-local-path"))
        .expect("set storage_root");

    // Export → parse JSON → verify portable settings are present + machine-local
    // settings are absent.
    let json = export_project(&conn).expect("export");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("parse");
    let settings = parsed["appSettings"].as_array().expect("appSettings array");
    let keys: Vec<&str> = settings.iter().filter_map(|s| s["key"].as_str()).collect();
    assert!(
        keys.contains(&"screening_custom_logic"),
        "portable setting screening_custom_logic must be exported: {keys:?}"
    );
    assert!(
        keys.contains(&"screening_mode"),
        "portable setting screening_mode must be exported: {keys:?}"
    );
    assert!(
        keys.contains(&"embedding_backend"),
        "portable setting embedding_backend must be exported: {keys:?}"
    );
    assert!(
        !keys.contains(&"embedding_model_override"),
        "machine-local embedding_model_override must NOT be exported: {keys:?}"
    );
    assert!(
        !keys.contains(&"storage_root"),
        "machine-local storage_root must NOT be exported: {keys:?}"
    );
    assert!(
        !keys.contains(&"flag_premium"),
        "machine-local flag_premium must NOT be exported: {keys:?}"
    );

    // Import into a fresh DB → verify the portable settings round-tripped.
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    let restored_logic = app_settings_repo::get_screening_custom_logic(&conn2)
        .expect("get_screening_custom_logic")
        .expect("screening_custom_logic must be restored");
    assert_eq!(restored_logic, custom_logic, "screening_custom_logic must round-trip verbatim");

    let restored_mode = app_settings_repo::get_screening_mode(&conn2).expect("get_screening_mode");
    assert_eq!(
        restored_mode,
        app_settings_repo::ScreeningMode::Enhanced,
        "screening_mode must round-trip"
    );

    // The embedding backend preference round-trips (portable): the imported
    // selection restores verbatim; readiness for it is re-evaluated on the
    // target machine, never implied by the restore.
    let restored_backend = app_settings_repo::get_embedding_backend(&conn2)
        .expect("get_embedding_backend after import");
    assert_eq!(
        restored_backend,
        bango_lib::embedding::backend::EmbeddingBackend::BangoLocal,
        "embedding_backend must round-trip with the backup"
    );

    // The fresh DB's storage_root must NOT have been clobbered by the backup's
    // value (which was deliberately excluded). It should resolve to the
    // platform default (or whatever the fresh DB computed), not /tmp/...
    let restored_root = app_settings_repo::get_storage_root(&conn2).expect("get_storage_root");
    assert_ne!(
        restored_root, "/tmp/machine-local-path",
        "machine-local storage_root must NOT be imported (would clobber target machine's path)"
    );
}

/// An old backup without an `appSettings` field must import cleanly
/// (`#[serde(default)]`). Regression for backward-compat with pre-feature
/// backups.
#[test]
fn import_old_backup_without_app_settings_field() {
    use bango_lib::db::app_settings_repo;

    let conn = setup_db();
    let old_backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null
    }"#;

    import_project(&conn, old_backup).expect("import of old backup should succeed");

    // No app_settings were in the backup → the target machine's values are
    // untouched (absent → defaults).
    assert_eq!(
        app_settings_repo::get_screening_custom_logic(&conn).expect("get"),
        None,
        "absent setting in old backup must not set anything"
    );
}

/// A hand-edited backup that adds a non-allowlisted key to `appSettings`
/// must NOT be imported (defense-in-depth against the allowlist being
/// bypassed by manual editing).
#[test]
fn import_ignores_non_allowlisted_app_settings() {
    use bango_lib::db::app_settings_repo;

    let conn = setup_db();
    let malicious_backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null,
        "appSettings": [
            {"key": "storage_root", "value": "/tmp/attacker-path"},
            {"key": "flag_premium", "value": "true"}
        ]
    }"#;

    import_project(&conn, malicious_backup).expect("import should succeed (ignoring bad keys)");

    // storage_root must NOT have been overwritten by the malicious value.
    let root = app_settings_repo::get_storage_root(&conn).expect("get_storage_root");
    assert_ne!(root, "/tmp/attacker-path", "non-allowlisted storage_root must be ignored");
    // flag_premium must NOT have been flipped to true.
    let premium = app_settings_repo::get_setting(&conn, "flag_premium").expect("get_setting");
    assert_ne!(premium.as_deref(), Some("true"), "non-allowlisted flag_premium must be ignored");
}

/// Genuine orphan audit entries (article_id references a non-existent
/// article) must be dropped on export so they don't propagate into backups
/// and crash the import path on FK-bound tables. Runtime deletes already
/// cascade via ON DELETE CASCADE; this test covers the defense-in-depth case
/// where an orphan was inserted while foreign_keys were OFF (e.g. an older
/// non-transactional import). Covers the export filter in `export_project`.
#[test]
fn export_drops_genuine_orphan_audit_entry() {
    let conn = setup_db();

    // Seed one article + a bound audit entry (the legitimate case).
    let a = article_repo::insert_article(&conn, &new_article("Survivor")).expect("insert");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");
    audit_repo::create_entry(&conn, &a.id, "import", None, None, Some("ok"), "system")
        .expect("create bound audit");

    // Simulate an orphan: disable FK, insert a row pointing at a ghost article,
    // then re-enable FK. This mirrors how orphans historically entered the DB
    // (imports ran with foreign_keys=OFF before the explicit purge sequence
    // existed; a malformed backup could insert a row referencing an absent id).
    conn.execute("PRAGMA foreign_keys = OFF", []).expect("disable fk");
    conn.execute(
        "INSERT INTO audit_entries (id, article_id, timestamp, action, details, source) \
         VALUES ('orphan-1', 'ghost-article-id', '2026-01-01T00:00:00Z', 'import', 'orphan', 'system')",
        [],
    )
    .expect("insert orphan");
    conn.execute("PRAGMA foreign_keys = ON", []).expect("re-enable fk");

    // Pre-condition: the orphan row exists.
    let orphan_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_entries WHERE id = 'orphan-1'", [], |row| row.get(0))
        .expect("count orphans");
    assert_eq!(orphan_count, 1, "pre: orphan must exist");

    // Export.
    let json = export_project(&conn).expect("export");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("parse");

    // The orphan must be absent from the backup JSON.
    let orphan_in_backup = parsed["auditEntries"]
        .as_array()
        .expect("auditEntries array")
        .iter()
        .any(|e| e["id"] == "orphan-1");
    assert!(!orphan_in_backup, "genuine orphan audit entry must be dropped on export");

    // The legitimate bound entry must survive.
    let bound_in_backup = parsed["auditEntries"]
        .as_array()
        .expect("auditEntries array")
        .iter()
        .any(|e| e["articleId"] == a.id);
    assert!(bound_in_backup, "legitimate article-bound audit entry must survive export");
}

/// System-level audit entries (article_id IS NULL, e.g. errors, search
/// strategies) AND historical empty-string rows (article_id = '', from older
/// write paths) must BOTH survive export. The export filter preserves both
/// shapes; dropping either would silently delete legitimate audit-trail
/// history. Covers the export filter in `export_project`.
#[test]
fn export_preserves_null_and_empty_string_system_entries() {
    let conn = setup_db();

    // Seed an article so the table is non-empty (keeps the test realistic).
    let a = article_repo::insert_article(&conn, &new_article("Context")).expect("insert");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    // System-level entry written the modern way: article_id = NULL.
    audit_repo::log_error(&conn, "modern system error").expect("log_error");

    // System-level entry written the historical way: article_id = '' (the
    // malformed shape found in old backups + the shipped demo project before
    // this fix). Inserted with FK off to bypass the constraint.
    conn.execute("PRAGMA foreign_keys = OFF", []).expect("disable fk");
    conn.execute(
        "INSERT INTO audit_entries (id, article_id, timestamp, action, details, source) \
         VALUES ('legacy-empty-1', '', '2026-01-01T00:00:00Z', 'error', 'legacy system error', 'system')",
        [],
    )
    .expect("insert legacy empty-string entry");
    conn.execute("PRAGMA foreign_keys = ON", []).expect("re-enable fk");

    // Export.
    let json = export_project(&conn).expect("export");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("parse");
    let entries = parsed["auditEntries"].as_array().expect("auditEntries array");

    // Both system entries must be present.
    let has_null_entry = entries
        .iter()
        .any(|e| e["id"] != "legacy-empty-1" && e["articleId"].is_null() && e["action"] == "error");
    assert!(has_null_entry, "NULL article_id system entry must survive export");

    let has_empty_entry = entries.iter().any(|e| e["id"] == "legacy-empty-1");
    assert!(has_empty_entry, "empty-string article_id system entry must survive export");
}

/// Historical backups (and the pre-fix demo project) carry system-level audit
/// entries with `"articleId": ""` (empty string) instead of the correct `null`.
/// On import, these must be normalized to SQL NULL so they don't violate the
/// `FOREIGN KEY (article_id) REFERENCES articles(id)` constraint on the
/// v006-rebuilt table. The row is preserved as a system-level entry, never
/// silently dropped. Covers the import normalization in `import_project`.
#[test]
fn import_normalizes_empty_string_article_id_to_null() {
    let conn = setup_db();

    // Craft a minimal backup with one system-level entry carrying articleId = "".
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [
            {
                "id": "sys-empty-1",
                "articleId": "",
                "timestamp": "2026-01-01T00:00:00Z",
                "action": "error",
                "details": "legacy system error",
                "source": "system"
            }
        ],
        "llmConfig": null
    }"#;

    import_project(&conn, backup).expect("import should succeed");

    // The entry must survive (not dropped) and be normalized to NULL.
    let row_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_entries WHERE id = 'sys-empty-1'", [], |row| {
            row.get(0)
        })
        .expect("count");
    assert_eq!(row_count, 1, "system entry must be preserved (not silently dropped)");

    let is_null: bool = conn
        .query_row(
            "SELECT article_id IS NULL FROM audit_entries WHERE id = 'sys-empty-1'",
            [],
            |row| row.get(0),
        )
        .expect("check null");
    assert!(is_null, "empty-string articleId must be normalized to NULL on import");

    // The details must survive too (round-trip integrity).
    let details: String = conn
        .query_row("SELECT details FROM audit_entries WHERE id = 'sys-empty-1'", [], |row| {
            row.get(0)
        })
        .expect("query details");
    assert_eq!(details, "legacy system error");
}

/// Audit entries with NULL details (e.g. dedup_flag with no details) must
/// survive a round-trip with details = NULL, not empty string.
#[test]
fn export_import_preserves_null_audit_details() {
    let conn = setup_db();

    let a = article_repo::insert_article(&conn, &new_article("Test Article")).expect("insert");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    // Create an audit entry with details = NULL.
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO audit_entries (id, article_id, timestamp, action, details, source) \
         VALUES (?1, ?2, ?3, 'dedup_flag', NULL, 'user')",
        rusqlite::params![id, a.id, now],
    )
    .expect("insert null-details audit");

    // Verify pre-condition.
    let is_null: bool = conn
        .query_row(
            "SELECT details IS NULL FROM audit_entries WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .expect("check details null");
    assert!(is_null, "pre: details must be NULL");

    // Export → import.
    let json = export_project(&conn).expect("export");
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    // Details must still be NULL.
    let is_null: bool = conn2
        .query_row(
            "SELECT details IS NULL FROM audit_entries WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .expect("check details null after import");
    assert!(is_null, "post: details must remain NULL after round-trip");
}

/// Import re-matches journals using the hardened `match_journal`, so a backup
/// whose article has `journal_index_id = NULL` (the backup never round-trips
/// that FK) and a symbol-variant journal name (`&` vs `and`) gets linked on
/// restore. This proves the Phase 1 symbol-folding fix flows through the
/// project-import path automatically.
#[test]
fn import_project_rematches_journals_with_symbol_variants() {
    let conn = setup_db();

    // Add a journal_index row using the "and" spelling.
    conn.execute(
        "INSERT INTO journal_index (id, journal_title, issn, eissn, is_system, source_file)
         VALUES ('j-pom', 'Production and Operations Management', '1059-1478', NULL, 1, 'test.csv')",
        [],
    )
    .expect("seed journal_index");

    // Insert an article whose journal uses the `&` spelling and has no link.
    let a = article_repo::insert_article(
        &conn,
        &NewArticle {
            title: "Supply Chain Resilience".to_string(),
            journal: Some("Production & Operations Management".to_string()),
            reference_type: Some("JOUR".to_string()),
            ..Default::default()
        },
    )
    .expect("insert article");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    // Export (journal_index_id is NOT exported; it is derived on import).
    let json = export_project(&conn).expect("export");

    // Import into a fresh DB that also has the same journal_index row (simulating
    // the restoring machine's local reference data).
    let conn2 = setup_db();
    conn2
        .execute(
            "INSERT INTO journal_index (id, journal_title, issn, eissn, is_system, source_file)
             VALUES ('j-pom', 'Production and Operations Management', '1059-1478', NULL, 1, 'test.csv')",
            [],
        )
        .expect("seed journal_index on target");
    import_project(&conn2, &json).expect("import");

    // The post-import rematch must have linked the article via the symbol-safe
    // name tier (`&` -> `and`).
    let linked_id: Option<String> = conn2
        .query_row("SELECT journal_index_id FROM articles WHERE id = ?1", params![a.id], |row| {
            row.get(0)
        })
        .expect("query journal_index_id");
    assert_eq!(linked_id.as_deref(), Some("j-pom"), "import must re-link symbol-variant journal");
}

/// ID-remap dedup for `reference_papers`: two backup rows sharing a DOI must
/// collapse to one row, with the second row's id written into `paper_id_map`
/// so downstream `article_reference_links` resolve to the surviving id.
/// Hand-edited JSON because the source DB enforces UNIQUE at INSERT time, so
/// the dedup can only be exercised via the JSON import path.
#[test]
fn import_reference_papers_dedup_via_doi() {
    let conn = setup_db();

    // Two reference papers sharing DOI "10.1234/dup" but different ids. The
    // first (`rp-survivor`) wins; the second (`rp-dupe`) must remap to it.
    // One article reference link points at the duplicate id; after import it
    // must resolve to the survivor.
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "referencePapers": [
            {
                "id": "rp-survivor",
                "title": "Original Paper",
                "authors": "[\"Smith, J.\"]",
                "abstractText": "First abstract",
                "doi": "10.1234/dup",
                "matchStatus": "unmatched",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "rp-dupe",
                "title": "Duplicate Paper",
                "authors": "[\"Jones, K.\"]",
                "abstractText": "Second abstract",
                "doi": "10.1234/dup",
                "matchStatus": "unmatched",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:00Z"
            }
        ],
        "articleReferenceLinks": [
            {
                "id": "rl-1",
                "parentArticleId": "ghost-article",
                "referencePaperId": "rp-dupe",
                "type": 0,
                "createdAt": "2026-01-01T00:00:00Z"
            }
        ],
        "llmConfig": null
    }"#;

    // Disable FK so the ghost-article link doesn't trip the constraint during
    // the import's article_reference_links phase (no articles in this backup).
    conn.execute("PRAGMA foreign_keys = OFF", []).expect("disable fk");
    import_project(&conn, backup).expect("import should succeed");
    conn.execute("PRAGMA foreign_keys = ON", []).expect("re-enable fk");

    // Only ONE reference_paper row survives (the duplicate was deduped).
    assert_eq!(count_rows(&conn, "reference_papers"), 1, "duplicate DOI must collapse to 1 row");

    // The survivor is the first-inserted row (rp-survivor).
    let survivor_id: String = conn
        .query_row("SELECT id FROM reference_papers WHERE doi = '10.1234/dup'", [], |row| {
            row.get(0)
        })
        .expect("query survivor");
    assert_eq!(survivor_id, "rp-survivor", "first-inserted row must win the dedup");

    // The article_reference_link that pointed at `rp-dupe` must now point at
    // `rp-survivor` (the remap fired).
    let linked_paper_id: String = conn
        .query_row(
            "SELECT reference_paper_id FROM article_reference_links WHERE id = 'rl-1'",
            [],
            |row| row.get(0),
        )
        .expect("query link");
    assert_eq!(
        linked_paper_id, "rp-survivor",
        "downstream link must resolve to the surviving paper id via paper_id_map"
    );
}

/// ID-remap dedup for `biblio_terms`: two backup rows sharing the same
/// `normalized_term` but differing `term_type` must BOTH survive (the UNIQUE
/// constraint is composite: `(normalized_term, term_type)`). This locks down
/// the composite-key lookup strategy so it is not accidentally collapsed into
/// the single-column strategy used for authors/institutions.
#[test]
fn import_biblio_terms_dedup_composite_key() {
    let conn = setup_db();

    // Two terms sharing normalized_term "machine learning" but with different
    // term_type values. Both must survive because the UNIQUE constraint is on
    // (normalized_term, term_type), not normalized_term alone.
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "biblioTerms": [
            {
                "id": "bt-keyword",
                "normalizedTerm": "machine learning",
                "rawTerm": "Machine Learning",
                "termType": "keyword",
                "articleCount": 1,
                "createdAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "bt-noun",
                "normalizedTerm": "machine learning",
                "rawTerm": "machine learning",
                "termType": "noun_phrase",
                "articleCount": 2,
                "createdAt": "2026-01-01T00:00:00Z"
            }
        ],
        "llmConfig": null
    }"#;

    import_project(&conn, backup).expect("import should succeed");

    // BOTH rows must survive (composite key, not single-column).
    assert_eq!(
        count_rows(&conn, "biblio_terms"),
        2,
        "composite-key dedup: same normalized_term, different term_type must both survive"
    );

    // Verify both rows are distinct on term_type.
    let types: Vec<String> = conn
        .prepare("SELECT term_type FROM biblio_terms WHERE normalized_term = 'machine learning' ORDER BY term_type")
        .expect("prepare")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query_map")
        .filter_map(|r| r.ok())
        .collect();
    assert_eq!(types, vec!["keyword", "noun_phrase"], "both term_type variants must be present");
}

/// A backup that DOES include `project_name` must replace the target's
/// pre-existing name on import (the upsert path already handles this; this
/// test locks down the contract so a future refactor of `import_app_settings`
/// does not silently regress it).
#[test]
fn import_replaces_existing_project_name_when_backup_has_one() {
    let conn = setup_db();
    // Target already has a project name set.
    app_settings_repo::set_project_name(&conn, "Old Project Name").expect("set old name");
    assert_eq!(
        app_settings_repo::get_project_name(&conn).unwrap().as_deref(),
        Some("Old Project Name"),
        "pre: target has a name"
    );

    // Backup carries a different project name.
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "3.0.7"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null,
        "appSettings": [
            {"key": "project_name", "value": "Imported Project Name"}
        ]
    }"#;

    import_project(&conn, backup).expect("import should succeed");

    // The backup's name must replace the target's pre-existing name.
    assert_eq!(
        app_settings_repo::get_project_name(&conn).unwrap().as_deref(),
        Some("Imported Project Name"),
        "backup with project_name must replace the target's existing name"
    );
}

/// A backup that does NOT include `project_name` (e.g. the demo project, or a
/// backup created before the feature shipped) must CLEAR the target's
/// pre-existing name on import. `project_name` is project identity - when the
/// user imports a different project (articles/aims/criteria all replaced), the
/// old project's name must not survive over the new data. Cleared = NULL so the
/// dashboard reverts to its "Project Dashboard" fallback.
#[test]
fn import_clears_existing_project_name_when_backup_lacks_one() {
    let conn = setup_db();
    // Target already has a project name set.
    app_settings_repo::set_project_name(&conn, "Old Project Name").expect("set old name");
    assert_eq!(
        app_settings_repo::get_project_name(&conn).unwrap().as_deref(),
        Some("Old Project Name"),
        "pre: target has a name"
    );

    // Backup has an `appSettings` array but NO `project_name` entry (simulates
    // the demo project, which carries screening settings but predates the
    // project_name feature).
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "3.0.7"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "llmConfig": null,
        "appSettings": [
            {"key": "screening_mode", "value": "abstract"}
        ]
    }"#;

    import_project(&conn, backup).expect("import should succeed");

    // The target's pre-existing name must be cleared (NULL), so the dashboard
    // reverts to the "Project Dashboard" fallback instead of showing the old
    // project's name over the newly-imported data.
    assert_eq!(
        app_settings_repo::get_project_name(&conn).unwrap(),
        None,
        "backup without project_name must clear the target's existing name"
    );
}

/// Restoring a legacy backup must store `articles.doi` in canonical form
/// (trim, strip prefix, lowercase, placeholder -> NULL). Migration v009
/// cannot backstop this path: it runs at startup, before any restore.
#[test]
fn import_articles_normalizes_legacy_doi() {
    let conn = setup_db();

    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [
            {
                "id": "a-legacy",
                "title": "Legacy Article",
                "abstractText": "Legacy abstract",
                "status": "working",
                "doi": "https://doi.org/10.1/AbC",
                "importedAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "a-placeholder",
                "title": "Placeholder Article",
                "abstractText": "Placeholder abstract",
                "status": "working",
                "doi": "NA",
                "importedAt": "2026-01-01T00:00:00Z"
            }
        ],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "referencePapers": [],
        "articleReferenceLinks": [],
        "llmConfig": null
    }"#;

    import_project(&conn, backup).expect("import should succeed");

    let legacy_doi: Option<String> = conn
        .query_row("SELECT doi FROM articles WHERE id = 'a-legacy'", [], |row| row.get(0))
        .expect("query legacy article");
    assert_eq!(legacy_doi.as_deref(), Some("10.1/abc"), "legacy DOI must import canonically");

    let placeholder_doi: Option<String> = conn
        .query_row("SELECT doi FROM articles WHERE id = 'a-placeholder'", [], |row| row.get(0))
        .expect("query placeholder article");
    assert_eq!(placeholder_doi, None, "placeholder DOI must import as NULL");
}

/// Restoring a backup whose reference-paper DOIs differ only in casing must
/// collapse them onto one canonical row (no case-variant duplicates), with the
/// duplicate id remapped onto the survivor.
#[test]
fn import_reference_papers_dedups_case_variant_doi() {
    let conn = setup_db();

    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "2.5.6"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [],
        "referencePapers": [
            {
                "id": "rp-survivor",
                "title": "Original Paper",
                "authors": "[\"Smith, J.\"]",
                "doi": "10.1234/Dup",
                "matchStatus": "unmatched",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "rp-dupe",
                "title": "Duplicate Paper",
                "authors": "[\"Jones, K.\"]",
                "doi": "10.1234/dup",
                "matchStatus": "unmatched",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:00Z"
            }
        ],
        "articleReferenceLinks": [
            {
                "id": "rl-1",
                "parentArticleId": "ghost-article",
                "referencePaperId": "rp-dupe",
                "type": 0,
                "createdAt": "2026-01-01T00:00:00Z"
            }
        ],
        "llmConfig": null
    }"#;

    conn.execute("PRAGMA foreign_keys = OFF", []).expect("disable fk");
    import_project(&conn, backup).expect("import should succeed");
    conn.execute("PRAGMA foreign_keys = ON", []).expect("re-enable fk");

    assert_eq!(
        count_rows(&conn, "reference_papers"),
        1,
        "case-variant DOIs must collapse to 1 row"
    );

    let (survivor_id, stored_doi): (String, String) = conn
        .query_row("SELECT id, doi FROM reference_papers", [], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query survivor");
    assert_eq!(survivor_id, "rp-survivor", "first-inserted row must win the dedup");
    assert_eq!(stored_doi, "10.1234/dup", "survivor DOI must be canonical lowercase");

    let linked_paper_id: String = conn
        .query_row(
            "SELECT reference_paper_id FROM article_reference_links WHERE id = 'rl-1'",
            [],
            |row| row.get(0),
        )
        .expect("query link");
    assert_eq!(linked_paper_id, "rp-survivor", "case-variant dupe id must remap to survivor");
}

// Backup cloud-triple restore precedence keys on `has_config`, never on
// `llm_backend`: a bango_ai selection neither blocks the backup triple from
// restoring onto an unconfigured machine nor changes the portable-selection
// semantics (the machine's backend row survives an import without one).
#[test]
fn cloud_row_restore_precedence_ignores_llm_backend() {
    let conn = setup_db();
    app_settings_repo::set_llm_backend(&conn, bango_lib::llm::backend::LlmBackend::BangoAi)
        .expect("select bango_ai");

    // Unconfigured machine: the backup triple wins regardless of the backend.
    let backup = backup_with_llm_config("openai", "https://api.openai.com/v1", "gpt-4o-mini");
    import_project(&conn, &backup).expect("import should succeed");
    let model: String = conn
        .query_row("SELECT model_name FROM llm_config WHERE id = 1", [], |r| r.get(0))
        .expect("backup triple restored");
    assert_eq!(model, "gpt-4o-mini");

    // The machine's backend selection is untouched by a backup without one.
    assert_eq!(
        app_settings_repo::get_llm_backend(&conn).expect("backend"),
        bango_lib::llm::backend::LlmBackend::BangoAi
    );
}

/// GitHub issue #4: tags whose names are purely numeric (e.g. Zotero year
/// keywords "2020"/"2021") crashed restore with
/// `UNIQUE constraint failed: tags.name` because `serialize_table`'s JSON-first
/// TEXT parsing exported them as bare JSON numbers and `get_str`'s `.as_str()`
/// read every one of them back as "".
#[test]
fn export_import_round_trips_numeric_tag_names() {
    let conn = setup_db();

    conn.execute(
        "INSERT INTO tags (id, name, source) VALUES ('tag-num-1', '2020', 'ris_keyword')",
        [],
    )
    .expect("seed numeric tag 1");
    conn.execute(
        "INSERT INTO tags (id, name, source) VALUES ('tag-num-2', '2021', 'ris_keyword')",
        [],
    )
    .expect("seed numeric tag 2");
    conn.execute(
        "INSERT INTO tags (id, name, source) VALUES ('tag-normal', 'ml', 'user_created')",
        [],
    )
    .expect("seed normal tag");

    let a = article_repo::insert_article(&conn, &new_article("Numeric Tags Article"))
        .expect("insert article");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");
    conn.execute(
        "INSERT INTO article_tags (article_id, tag_id) VALUES (?1, 'tag-num-1'), (?1, 'tag-num-2')",
        params![a.id],
    )
    .expect("seed article_tags");

    let json = export_project(&conn).expect("export");

    // Exported tag names must be JSON strings, not bare numbers: a bare `2020`
    // cannot be read back by `.as_str()` on import (the issue-#4 root cause).
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("JSON parse");
    let names: Vec<String> = parsed["tags"]
        .as_array()
        .expect("tags array")
        .iter()
        .map(|t| {
            t["name"]
                .as_str()
                .unwrap_or_else(|| panic!("tag name must be a JSON string, got: {t}"))
                .to_string()
        })
        .collect();
    assert_eq!(names.len(), 3);

    // Restore into a fresh (empty) DB must succeed with names + links intact.
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import must succeed (issue #4 crash)");

    let restored: Vec<String> = {
        let mut stmt = conn2.prepare("SELECT name FROM tags ORDER BY name").expect("prepare");
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).expect("query");
        rows.filter_map(|r| r.ok()).collect()
    };
    assert_eq!(restored, vec!["2020".to_string(), "2021".to_string(), "ml".to_string()]);

    let link_count: i64 = conn2
        .query_row("SELECT COUNT(*) FROM article_tags", [], |row| row.get(0))
        .expect("count article_tags");
    assert_eq!(link_count, 2);
}

/// The legacy emitted shape (Bango 3.5.4 backups): `serialize_table` parsed
/// scalar TEXT as JSON, so purely numeric tag names appear as bare JSON
/// numbers. Restoring such an existing backup must succeed (GitHub issue #4)
/// and coerce the scalars back to their TEXT form.
#[test]
fn import_numeric_tag_names_from_v3_backup() {
    let conn = setup_db();

    // Hand-crafted in the legacy shape: `"name": 2020` (bare number),
    // `"name": true` (bare boolean), numeric audit details.
    let backup = r#"{
        "metadata": {
            "specVersion": "3.0",
            "exportedAt": "2026-01-01T00:00:00Z",
            "appName": "Bango",
            "appVersion": "3.5.4"
        },
        "researchAims": [],
        "criteria": [],
        "articles": [],
        "tags": [
            { "id": "tag-a", "name": 2020, "source": "ris_keyword" },
            { "id": "tag-b", "name": 2021, "source": "ris_keyword" },
            { "id": "tag-c", "name": "ml", "source": "user_created" },
            { "id": "tag-d", "name": true, "source": "ris_keyword" }
        ],
        "labels": [],
        "articleTags": [],
        "articleLabels": [],
        "auditEntries": [
            {
                "id": "sys-num-1",
                "articleId": null,
                "timestamp": "2026-01-01T00:00:00Z",
                "action": "error",
                "details": 404,
                "source": "system"
            }
        ],
        "llmConfig": null
    }"#;

    import_project(&conn, backup)
        .expect("import must succeed (issue #4: UNIQUE constraint failed: tags.name)");

    let names: Vec<String> = {
        let mut stmt = conn.prepare("SELECT name FROM tags ORDER BY name").expect("prepare");
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).expect("query");
        rows.filter_map(|r| r.ok()).collect()
    };
    assert_eq!(
        names,
        vec!["2020".to_string(), "2021".to_string(), "ml".to_string(), "true".to_string()]
    );

    // Numeric audit details must coerce back to text, not bind NULL.
    let details: String = conn
        .query_row("SELECT details FROM audit_entries WHERE id = 'sys-num-1'", [], |r| r.get(0))
        .expect("query details");
    assert_eq!(details, "404");
}

/// Article/reference-paper TEXT columns (volume, issue, start_page, end_page)
/// are almost always purely numeric, so the JSON-first TEXT parse emitted them
/// as bare numbers and the import silently bound NULL. They must round-trip.
#[test]
fn export_import_preserves_numeric_text_fields() {
    let conn = setup_db();

    let mut article = new_article("Numeric Fields Article");
    article.volume = Some("30".to_string());
    article.issue = Some("4".to_string());
    article.start_page = Some("123".to_string());
    article.end_page = Some("124".to_string());
    let a = article_repo::insert_article(&conn, &article).expect("insert article");
    article_repo::move_to_working(&conn, &a.id).expect("move to working");

    conn.execute(
        "INSERT INTO reference_papers (id, title, authors, volume, issue, start_page, end_page, match_status, created_at, updated_at) \
         VALUES ('rp-num-1', 'Numeric Ref Paper', '[\"Author\"]', '12', '2', '55', '71', 'unmatched', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .expect("seed reference paper");

    let json = export_project(&conn).expect("export");
    let conn2 = setup_db();
    import_project(&conn2, &json).expect("import");

    let (volume, issue, start_page, end_page): (String, String, String, String) = conn2
        .query_row(
            "SELECT volume, issue, start_page, end_page FROM articles WHERE id = ?1",
            params![a.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query article numeric fields");
    assert_eq!(
        (volume.as_str(), issue.as_str(), start_page.as_str(), end_page.as_str()),
        ("30", "4", "123", "124")
    );

    let (rp_volume, rp_issue, rp_start, rp_end): (String, String, String, String) = conn2
        .query_row(
            "SELECT volume, issue, start_page, end_page FROM reference_papers WHERE id = 'rp-num-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query reference paper numeric fields");
    assert_eq!(
        (rp_volume.as_str(), rp_issue.as_str(), rp_start.as_str(), rp_end.as_str()),
        ("12", "2", "55", "71")
    );
}
