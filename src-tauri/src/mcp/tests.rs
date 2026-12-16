use super::*;
use crate::domain::Entry;
use crate::meetings::domain::*;
use rusqlite::Connection;

#[test]
fn semantic_candidates_survive_partial_keyword_matches_in_stable_order() {
    use ranking::{merge, Hit};
    let mut hits: Vec<_> = (0..8)
        .map(|i| Hit {
            id: i.to_string(),
            date: None,
            length: 9,
            evidence: (1. - i as f32 * 0.01, 0, 0),
            semantic: match i {
                6 | 7 => Some((0.6, 1, 80)),
                _ => None,
            },
        })
        .collect();
    merge(&mut hits);
    let ids: Vec<_> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, ["0", "1", "2", "6", "7", "3", "4", "5"]);
    assert_eq!(hits[3].evidence, (0.6, 1, 80));
}

#[test]
fn topic_and_phrase_search_both_current_fields_without_counting_twice() {
    let mut e = Entry::new("sample".into(), "microphone", "title".into(), None, 12., 5);
    e.transcript = Some("company site and um".into());
    e.transcript_revision = 1;
    e.transformed = Some("Business website for the company".into());
    e.transformed_revision = Some(1);
    let mut index = history::Index::default();
    index.docs.insert(e.id.clone(), history::Doc::dictation(e));
    let mut search = |args: Value| query::run(&mut index, "search_history", &args).unwrap();
    let concise = search(json!({"topic":"business website"}));
    assert_eq!(
        search(json!({"topic":"that thing I dictated about the business website"})),
        concise
    );
    assert_eq!(concise["matches"], 1);
    assert_eq!(concise["results"][0]["match"]["field"], "transformed");
    assert_eq!(concise["results"][0]["words"], 4);
    assert_eq!(search(json!({"phrase":"company"}))["matches"], 1);
    assert_eq!(
        search(json!({"phrase":"company"}))["results"][0]["match"]["field"],
        "transcript"
    );
    assert_eq!(search(json!({"phrase":"business website"}))["matches"], 1);
    assert_eq!(search(json!({"phrase":"um business"}))["matches"], 0);
    assert_eq!(
        search(json!({"topic":"website","filter":{"field":"transcript"}}))["matches"],
        0
    );
    assert_eq!(
        search(json!({"topic":"website","filter":{"min_words":5}}))["matches"],
        0
    );
    assert_eq!(
        search(json!({"topic":"website","filter":{"field":"transformed","min_words":5}}))
            ["matches"],
        1
    );
    assert_eq!(
        query::run(&mut index, "history_stats", &json!({"phrase":"company"})).unwrap()["total"]
            ["occurrences"],
        1
    );
    assert_eq!(
        query::run(
            &mut index,
            "read_history",
            &json!({"id":"sample","revision":1})
        )
        .unwrap()["parts"][0]["text"],
        "company site and um"
    );
}

#[test]
fn desktop_index_tracks_edits_deletions_and_paused_refreshes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = Connection::open(root.join("x-talk.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/001.sql"))
        .unwrap();
    let mut e = Entry::new("id".into(), "microphone", "Fixture".into(), None, 1., 0);
    e.transcript = Some("winter garden".into());
    e.original_transcript = Some("old wording".into());
    e.transformed = Some("garden in winter".into());
    e.transformed_revision = Some(e.transcript_revision);
    db.execute(
        "INSERT INTO entries(id,document) VALUES('id',?1)",
        [serde_json::to_string(&e).unwrap()],
    )
    .unwrap();
    let mut idx = history::Index::default();
    let refresh = |index: &mut history::Index| {
        index
            .refresh_with(root, (true, false), |d| {
                desktop::prepare(d, None, &|| false)
            })
            .unwrap()
    };
    assert!(refresh(&mut idx));
    assert_eq!(idx.docs["id"].parts.len(), 2);
    assert!(!refresh(&mut idx));
    e.revision += 1;
    e.transcript_revision += 1;
    e.transcript = Some("summer garden".into());
    db.execute(
        "UPDATE entries SET document=?1",
        [serde_json::to_string(&e).unwrap()],
    )
    .unwrap();
    assert!(idx
        .refresh_with(root, (true, false), |_| Err("paused"))
        .is_err());
    assert!(refresh(&mut idx));
    assert_eq!(idx.docs["id"].parts.len(), 1);
    assert_eq!(idx.docs["id"].parts[0].text, "summer garden");
    db.execute_batch("DELETE FROM entries").unwrap();
    assert!(refresh(&mut idx));
    assert!(idx.docs.is_empty());
}

#[test]
fn scoped_search_stats_paging_and_revocation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = access::Host::new(root);
    let auth = host.db().unwrap();
    auth.execute_batch("INSERT INTO grants VALUES('id','Test','test-hash',1,0)")
        .unwrap();
    let db = Connection::open(root.join("x-talk.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/001.sql"))
        .unwrap();
    for (id, text) in [("a", "Um, summary. UM"), ("b", "Website redesign")] {
        let mut e = Entry::new(
            id.into(),
            "microphone",
            "Private title".into(),
            Some("private.wav".into()),
            1.,
            10,
        );
        e.created = "2026-12-09T14:00:00Z".into();
        e.transcript = Some(text.into());
        e.transcript_revision = 2;
        e.transformed = Some("Stale transformation".into());
        e.transformed_revision = Some(1);
        e.original_transcript = Some("First version".into());
        db.execute(
            "INSERT INTO entries(id,document) VALUES(?1,?2)",
            [id, &serde_json::to_string(&e).unwrap()],
        )
        .unwrap();
    }
    let mut index = history::Index::default();
    let mut run = |name: &str, args: Value| {
        call(
            &mut index,
            root,
            "test-hash",
            &json!({"name":name,"arguments":args}),
        )
    };
    let stats = run("history_stats", json!({"phrase":"um"})).unwrap();
    assert_eq!(
        stats["total"],
        json!({"records":2,"words":5,"occurrences":2,"records_with_hits":1,"per_thousand":400.0})
    );
    let first = run("search_history", json!({"limit":1})).unwrap();
    assert!(!first.to_string().contains("private.wav"));
    let second = run(
        "search_history",
        json!({"limit":1,"cursor":first["next_cursor"]}),
    )
    .unwrap();
    assert_ne!(first["results"][0]["id"], second["results"][0]["id"]);
    let result=run("search_history",json!({"phrase":"um","filter":{"from":"2026-12-09T06:00:00-05:00","until":"2026-12-09T12:00:00-05:00"}})).unwrap();
    assert_eq!(result["matches"], 1);
    assert_eq!(
        run("search_history", json!({"filter":{"field":"transformed"}})).unwrap()["matches"],
        0
    );
    let read = json!({"id":"a","revision":1,"field":"original"});
    assert_eq!(
        run("read_history", read.clone()).unwrap()["parts"][0]["text"],
        "First version"
    );
    assert!(run("read_history", json!({"id":"a","revision":0})).is_err());
    assert!(run("search_history", json!({"sql":"ignored"})).is_err());
    db.execute_batch("UPDATE entries SET deleting=1 WHERE id='a'")
        .unwrap();
    assert!(run("read_history", read).is_err());
    assert!(run(
        "search_history",
        json!({"limit":1,"cursor":first["next_cursor"]})
    )
    .is_err());
    auth.execute_batch("DELETE FROM grants").unwrap();
    assert_eq!(run("search_history", json!({})), Err(access::DENIED));
    drop(host);
    assert_eq!(access::authorize(root, "test-hash"), Err(access::DENIED));
}

#[test]
fn corrected_meeting_speaker_time_precision_and_long_reads() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("meetings")).unwrap();
    let db = Connection::open(root.join("meetings/meetings.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/meetings/001.sql"))
        .unwrap();
    let mut m = Meeting::new("Title".into(), SourceKind::Recording, None);
    m.meeting_date = Some(MeetingDate::entered("2026-12-09").unwrap());
    m.transcript = Some(Transcript {
        generation: "g".into(),
        provider: "synthetic".into(),
        model: None,
        names: Default::default(),
        corrections: Default::default(),
        merges: vec![],
        turns: vec![Turn {
            id: "t".into(),
            speaker: "A".into(),
            text: "initial".into(),
            start: 0.,
            end: 1.,
            words: vec![],
        }],
    });
    m.mark_me(Some("A".into())).unwrap();
    m.name_speaker("A", "Sam").unwrap();
    m.correct(
        "t",
        Some(Correction {
            text: Some(format!("pricing {}", "猫".repeat(12000))),
            speaker: None,
        }),
    )
    .unwrap();
    db.execute(
        "INSERT INTO meetings VALUES(?1,'',0,?2)",
        [&m.id, &serde_json::to_string(&m).unwrap()],
    )
    .unwrap();
    let mut index = history::Index::default();
    index.refresh(root, (false, true)).unwrap();
    let hits = desktop::matches(&index, None, "PRICING", true);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].turn["id"], "t");
    assert_eq!(hits[0].speaker.as_deref(), Some("Sam"));
    let search = query::run(
        &mut index,
        "search_history",
        &json!({"filter":{"me":true,"speaker":"sam","from":"2026-12-09"},"phrase":"pricing"}),
    )
    .unwrap();
    assert_eq!(search["results"][0]["match"]["turn"]["id"], "t");
    assert_eq!(
        query::run(
            &mut index,
            "search_history",
            &json!({"filter":{"from":"2026-12-09T06:00:00Z"}})
        )
        .unwrap()["matches"],
        0
    );
    let read = query::run(
        &mut index,
        "read_history",
        &json!({"id":m.id,"revision":0,"turn":"t"}),
    )
    .unwrap();
    let end = query::run(
        &mut index,
        "read_history",
        &json!({"id":m.id,"revision":0,"turn":"t","offset":read["next_offset"]}),
    )
    .unwrap();
    assert_eq!(end["parts"][0]["text"], "猫".repeat(8));
    assert_eq!(
        query::run(
            &mut index,
            "read_history",
            &json!({"id":m.id,"revision":0,"field":"original"})
        )
        .unwrap()["parts"][0]["text"],
        "initial"
    );
}

#[cfg(feature = "desktop")]
#[tokio::test]
#[ignore = "downloads the public English model to an isolated directory"]
async fn download_and_verify_model() {
    let dir = tempfile::tempdir().unwrap();
    model::install(dir.path()).await.unwrap();
    assert!(model::Model::load(dir.path()).is_some());
    std::fs::write(dir.path().join("vocab.txt"), b"broken").unwrap();
    assert!(model::Model::load(dir.path()).is_none());
}

#[test]
#[ignore = "requires verified Potion files in XTALK_TEST_MODEL_DIR"]
fn semantic_match_without_shared_words() {
    let dir = std::env::var_os("XTALK_TEST_MODEL_DIR").unwrap();
    let model = model::Model::load(Path::new(&dir)).unwrap();
    assert!(!ranking::Topic::new(history::words("zyqvdgpxtr"), Some(&model)).enabled());
    let query = model.encode(&history::words("cats pets"));
    let score = |s: &str| {
        model
            .encode(&history::words(s))
            .iter()
            .zip(query)
            .map(|(a, b)| a * b)
            .sum::<f32>()
    };
    let yes = score("adopting a kitten");
    let no = score("company website redesign");
    assert!(yes >= 0.25 && yes > no, "{yes} vs {no}");
    let mut index = history::Index::default();
    for (id, text) in [
        ("a", "adopting a kitten"),
        ("b", "company website redesign"),
        ("c", "mountain climbing expedition"),
    ] {
        let mut e = Entry::new(id.into(), "microphone", "Example".into(), None, 1., 0);
        e.transcript = Some(text.into());
        let mut d = history::Doc::dictation(e);
        desktop::prepare(&mut d, Some(&model), &|| false).unwrap();
        index.docs.insert(id.into(), d);
    }
    let hits = desktop::matches(&index, Some(&model), "cats pets", false);
    assert_eq!(hits.len(), 1, "kitten score {yes}, website {no}");
    assert_eq!(hits[0].id, "a");
    assert!(hits[0].related);
    let damaged = tempfile::tempdir().unwrap();
    std::fs::copy(
        Path::new(&dir).join("vocab.txt"),
        damaged.path().join("vocab.txt"),
    )
    .unwrap();
    std::fs::write(damaged.path().join("model.safetensors"), b"partial").unwrap();
    assert!(model::Model::load(damaged.path()).is_none());
    for query in [
        "zyqvdgpxtr",
        "submarine volcanic geology",
        "medieval falconry gauntlets",
        "um",
    ] {
        assert!(desktop::matches(&index, Some(&model), query, false).is_empty());
    }
}
