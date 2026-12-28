use super::*;
#[path = "contracts.rs"]
mod contracts;
#[path = "evaluation.rs"]
mod evaluation;
thread_local! {
 static DURING:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const{std::cell::RefCell::new(None)};
}
pub(super) fn during_call() {
    if let Some(work) = DURING.take() {
        work()
    }
}
use crate::domain::Entry;
use crate::meetings::domain::*;
use rusqlite::Connection;

#[test]
fn semantic_candidates_survive_partial_keyword_matches_in_stable_order() {
    use ranking::{merge, Evidence, Hit};
    let mut hits: Vec<_> = (0..8)
        .map(|i| Hit {
            id: i.to_string(),
            date: None,
            length: 9,
            evidence: Evidence {
                score: 1. - i as f32 * 0.01,
                browse: Some((0, 0)),
                ..Default::default()
            },
            semantic: match i {
                6 | 7 => Some(Evidence {
                    score: 0.6,
                    semantic: Some((1, 80)),
                    ..Default::default()
                }),
                _ => None,
            },
        })
        .collect();
    merge(&mut hits);
    let ids: Vec<_> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, ["0", "1", "2", "6", "7", "3", "4", "5"]);
    assert_eq!(hits[3].evidence.anchor(), (1, 80));
}

#[test]
fn conversational_topics_keep_qualifiers_and_literal_constraints() {
    let focused = |text: &str| {
        ranking::focus(history::words(text))
            .into_iter()
            .map(|term| term.0.concat())
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (request, expected) in [
        (
            "Would you please find my notes about not buying paint on Friday?",
            "not buying paint friday",
        ),
        ("Where did we mention the old violin?", "old violin"),
        (
            "What did Morgan say about the lights?",
            "morgan say about lights",
        ),
        (
            "Why did our kitchen lights just flicker?",
            "kitchen lights flicker",
        ),
        (
            "Remind me what we said about meeting on Wednesday",
            "meeting wednesday",
        ),
        ("Did we ever discuss zyqvdgpxtr?", "zyqvdgpxtr"),
        ("What if scenarios", "what if scenarios"),
        ("Who concert", "who concert"),
        (
            "Where did I mention our US shipping rules?",
            "us shipping rules",
        ),
        ("Meeting minutes", "meeting minutes"),
        ("What did I say?", "what did say"),
        ("Could you find my notes on 北京?", "北京"),
    ] {
        assert_eq!(focused(request), expected, "{request}");
    }
    let mut idx = index_of(vec![
        meeting("Report", None, &[("A", "the old violin was missing")]),
        meeting(
            "Prompt",
            None,
            &[("A", "where did we mention the old violin")],
        ),
    ]);
    let phrase = json!({"phrase":"where did we mention the old violin"});
    assert_eq!(search(&mut idx, phrase.clone())["matches"], 1);
    let counts = query::run(&mut idx, "history_stats", &phrase).unwrap();
    assert_eq!(counts["total"]["occurrences"], 1);
    assert_eq!(counts["total"]["records"], 2);
    let found = search(
        &mut idx,
        json!({"topic":"Where did we mention the old violin?", "phrase":"missing"}),
    );
    assert_eq!(titles(&found), ["Report"]);
    assert_eq!(found["results"][0]["match"]["keywords"][0]["term"], "old");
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
    let transformed = search(json!({"phrase":"website"}));
    assert_eq!(transformed["results"][0]["match"]["field"], "transformed");
    assert_eq!(
        transformed["coverage"]["fields"],
        json!(["transcript", "transformed", "title"])
    );
    assert_eq!(concise["results"][0]["match"]["field"], "transformed");
    assert_eq!(concise["results"][0]["words"], 4);
    let scoped = json!({"phrase":"website","filter":{"field":"transcript"}});
    let found = search(scoped.clone());
    assert_eq!(found["matches"], 0);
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
        query::run(&mut index, "history_stats", &scoped).unwrap()["total"]["records_with_hits"],
        found["matches"]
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
    assert_eq!(run("search_history", json!({})), Err(access::DENIED.into()));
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

fn history(records: &[(&str, &str, &str)]) -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let db = Connection::open(dir.path().join("x-talk.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/001.sql"))
        .unwrap();
    for (id, title, text) in records {
        add(&db, id, title, text);
    }
    (dir, db)
}
fn add(db: &Connection, id: &str, title: &str, text: &str) {
    let mut e = Entry::new(id.into(), "microphone", title.into(), None, 1., 0);
    e.created = "2026-12-09T14:00:00Z".into();
    e.transcript = Some(text.into());
    db.execute(
        "INSERT INTO entries(id,document) VALUES(?1,?2)",
        [id, &serde_json::to_string(&e).unwrap()],
    )
    .unwrap();
}
fn meeting(title: &str, date: Option<&str>, turns: &[(&str, &str)]) -> Meeting {
    let mut m = Meeting::new(title.into(), SourceKind::Recording, None);
    m.meeting_date = date.map(|d| MeetingDate::entered(d).unwrap());
    m.transcript = (!turns.is_empty()).then(|| Transcript {
        generation: "g".into(),
        provider: "synthetic".into(),
        model: None,
        names: Default::default(),
        corrections: Default::default(),
        merges: vec![],
        turns: turns
            .iter()
            .enumerate()
            .map(|(i, (speaker, text))| Turn {
                id: format!("t{i}"),
                speaker: speaker.to_string(),
                text: text.to_string(),
                start: i as f64,
                end: i as f64 + 1.,
                words: vec![],
            })
            .collect(),
    });
    m
}
fn index_of(meetings: Vec<Meeting>) -> history::Index {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("meetings")).unwrap();
    let db = Connection::open(dir.path().join("meetings/meetings.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/meetings/001.sql"))
        .unwrap();
    for m in meetings {
        db.execute(
            "INSERT INTO meetings VALUES(?1,'',0,?2)",
            [&m.id, &serde_json::to_string(&m).unwrap()],
        )
        .unwrap();
    }
    let mut index = history::Index::default();
    index.refresh(dir.path(), (false, true)).unwrap();
    index
}
fn search(index: &mut history::Index, args: Value) -> Value {
    query::run(index, "search_history", &args).unwrap()
}
fn titles(found: &Value) -> Vec<&str> {
    let results = found["results"].as_array().unwrap();
    results
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect()
}

#[test]
fn clients_never_mistake_each_other_for_the_app() {
    use fs2::FileExt;
    let dir = tempfile::tempdir().unwrap();
    let host = access::Host::new(dir.path());
    host.db()
        .unwrap()
        .execute_batch("INSERT INTO grants VALUES('id','Test','hash',1,0)")
        .unwrap();
    assert_eq!(access::authorize(dir.path(), "hash"), Ok((true, false)));
    drop(host);
    let clients: Vec<_> = (0..4)
        .map(|_| {
            let root = dir.path().to_owned();
            std::thread::spawn(move || {
                (0..500).all(|_| access::authorize(&root, "hash") == Err(access::DENIED))
            })
        })
        .collect();
    assert!(clients.into_iter().all(|c| c.join().unwrap()));
    // A client that is checking while the app starts must not disable access for good.
    let client = std::fs::File::open(dir.path().join("mcp/running")).unwrap();
    FileExt::try_lock_shared(&client).unwrap();
    let host = access::Host::new(dir.path());
    assert!(host.db().is_err());
    drop(client);
    assert!(host.db().is_ok());
    assert_eq!(access::authorize(dir.path(), "hash"), Ok((true, false)));
}

#[test]
fn protocol_versions_follow_their_own_rules() {
    let mut index = history::Index::default();
    let mut send = |method: &str, params: Value| {
        let request = json!({"jsonrpc":"2.0","id":7,"method":method,"params":params});
        dispatch(&request, &mut index, Path::new("unused"), "hash")
    };
    let meta = |v: &str| json!({"_meta":{"io.modelcontextprotocol/protocolVersion":v}});
    for method in ["server/discover", "tools/list"] {
        let result = &send(method, meta("2026-07-28"))["result"];
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["cacheScope"], "public");
        assert!(result["ttlMs"].is_u64());
    }
    let refused = send("tools/list", meta("2099-01-01"));
    assert_eq!(refused["error"]["code"], -32022);
    assert_eq!(refused["error"]["data"]["requested"], "2099-01-01");
    assert_eq!(refused["error"]["data"]["supported"][0], "2026-07-28");
    // The handshake only negotiates versions that have one.
    for (asked, answer) in [
        ("2025-06-18", "2025-06-18"),
        ("2026-07-28", "2025-11-25"),
        ("unknown", "2025-11-25"),
    ] {
        let reply = send("initialize", json!({"protocolVersion":asked}));
        assert_eq!(reply["result"]["protocolVersion"], answer);
    }
}

#[test]
fn argument_errors_name_the_problem() {
    let list = tools();
    let problem = |tool: usize, args: Value| check(&list[tool]["inputSchema"], &args, "");
    for (tool, args, expected) in [
        (
            0,
            json!({"filter":{"speakr":"A"}}),
            "Unknown argument filter.speakr. Use added,",
        ),
        (
            0,
            json!({"limit":51}),
            "limit must be a whole number from 1 to 50.",
        ),
        (
            0,
            json!({"filter":{"kind":"call"}}),
            "filter.kind must be one of meeting, dictation.",
        ),
        (
            0,
            json!({"cursor":null}),
            "cursor must be text of 1 to 2000 bytes. Omit it instead",
        ),
        (1, json!({"id":"a"}), "Missing argument revision."),
        (2, json!([]), "arguments must be an object."),
    ] {
        let message = problem(tool, args).unwrap_err();
        assert!(message.starts_with(expected), "{message}");
    }
    assert!(problem(0, json!({"topic":"garden","filter":{"min_seconds":1.5}})).is_ok());
}

#[test]
fn unknown_dates_sort_last_in_both_directions() {
    let mut index = index_of(vec![
        meeting("undated", None, &[("A", "garden")]),
        meeting("later", Some("2026-01-01"), &[("A", "garden")]),
        meeting("earlier", Some("2020-01-01"), &[("A", "garden")]),
    ]);
    let oldest = search(&mut index, json!({"phrase":"garden","sort":"oldest"}));
    assert_eq!(titles(&oldest), ["earlier", "later", "undated"]);
    let newest = search(&mut index, json!({"phrase":"garden","sort":"newest"}));
    assert_eq!(titles(&newest), ["later", "earlier", "undated"]);
}

#[test]
fn paging_survives_unrelated_changes_but_not_changed_earlier_results() {
    let (dir, db) = history(&[("b", "b", "garden"), ("c", "c", "garden")]);
    let mut index = history::Index::default();
    let mut page = |cursor: Option<&Value>| {
        index.refresh(dir.path(), (true, false)).unwrap();
        let mut args = json!({"phrase":"garden","limit":1});
        if let Some(cursor) = cursor {
            args["cursor"] = cursor.clone();
        }
        query::run(&mut index, "search_history", &args)
    };
    let first = page(None).unwrap();
    assert_eq!(titles(&first), ["b"]);
    add(&db, "z", "z", "unrelated");
    let cursor = &first["next_cursor"];
    let second = page(Some(cursor)).unwrap();
    assert_eq!(titles(&second), ["c"]);
    assert!(second["next_cursor"].is_null());
    add(&db, "a", "a", "garden");
    assert!(page(Some(cursor)).is_err());
}

#[test]
fn an_unreadable_record_does_not_hide_the_others() {
    let (dir, db) = history(&[
        ("a", "a", "garden"),
        ("b", "b", "garden"),
        ("c", "c", "garden"),
    ]);
    db.execute_batch(
        "UPDATE entries SET document='{\"id\":\"b\",\"revision\":0}' WHERE id='b';
         UPDATE entries SET document='{broken' WHERE id='c';",
    )
    .unwrap();
    let mut index = history::Index::default();
    assert!(index
        .refresh_with(dir.path(), (true, false), |_| Ok(()))
        .unwrap());
    let found = search(&mut index, json!({"phrase":"garden"}));
    assert_eq!(titles(&found), ["a"]);
    assert_eq!(found["unreadable_records"], 2);
    assert!(!index
        .refresh_with(dir.path(), (true, false), |_| Ok(()))
        .unwrap());
    db.execute_batch("DELETE FROM entries WHERE id<>'a'")
        .unwrap();
    assert!(index
        .refresh_with(dir.path(), (true, false), |_| Ok(()))
        .unwrap());
    assert!(index.unreadable.is_empty());
}

#[test]
fn titles_are_returned_and_searched_without_changing_counts() {
    let mut index = index_of(vec![
        meeting("Orchard roadmap", None, &[("A", "we planned the harvest")]),
        meeting("Orchard import", None, &[]),
    ]);
    let found = search(&mut index, json!({"phrase":"roadmap"}));
    assert_eq!(titles(&found), ["Orchard roadmap"]);
    assert_eq!(found["results"][0]["match"]["field"], "title");
    assert_eq!(found["results"][0]["words"], 4);
    assert_eq!(search(&mut index, json!({"topic":"orchard"}))["matches"], 2);
    // Browsing lists readable records only, and one speaker never owns a title.
    assert_eq!(titles(&search(&mut index, json!({}))), ["Orchard roadmap"]);
    let speaker = json!({"phrase":"orchard","filter":{"speaker":"A"}});
    assert_eq!(search(&mut index, speaker)["matches"], 0);
    let stats = query::run(&mut index, "history_stats", &json!({"phrase":"orchard"})).unwrap();
    assert_eq!(stats["total"]["occurrences"], 0);
    // A date assigned by the recorder is shown but would match every query about that day.
    let (dir, _db) = history(&[("a", "Dec  9, 2026 · 09:00 AM", "garden")]);
    let mut index = history::Index::default();
    index.refresh(dir.path(), (true, false)).unwrap();
    assert_eq!(search(&mut index, json!({"phrase":"2026"}))["matches"], 0);
    let found = search(&mut index, json!({"phrase":"garden"}));
    assert_eq!(titles(&found), ["Dec  9, 2026 · 09:00 AM"]);
}

#[test]
fn text_without_word_spaces_is_searchable() {
    let (dir, _db) = history(&[
        ("ja", "ja", "今日は会議の予定です"),
        ("zh", "zh", "我们下周讨论花园计划"),
        ("mixed", "mixed", "Notes about the 会議室 booking"),
    ]);
    let mut index = history::Index::default();
    index.refresh(dir.path(), (true, false)).unwrap();
    let mut found = |args: Value| {
        let found = search(&mut index, args);
        titles(&found)
            .iter()
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        found(json!({"phrase":"会議","sort":"newest"})),
        ["ja", "mixed"]
    );
    assert_eq!(found(json!({"phrase":"花园计划"})), ["zh"]);
    assert_eq!(found(json!({"phrase":"議会"})), Vec::<String>::new());
    assert_eq!(found(json!({"topic":"花园"})), ["zh"]);
    // Sharing scattered characters is not a shared topic.
    assert_eq!(found(json!({"topic":"予会"})), Vec::<String>::new());
    assert_eq!(query::excerpt("会議 one two", 2), "会議 one two");
}

#[test]
fn neighbouring_turns_share_keywords_but_never_across_speaker_filters() {
    let mut index = index_of(vec![meeting(
        "Call",
        None,
        &[
            ("A", "What about the orchard fence"),
            ("B", "The carpenter can repair it on Monday"),
        ],
    )]);
    let topic = "orchard fence carpenter repair";
    let both = search(&mut index, json!({"topic":topic}));
    assert_eq!(both["matches"], 1);
    assert_eq!(both["results"][0]["match"]["turn"]["id"], "t0");
    let parts = &index.docs.values().next().unwrap().parts;
    let joined = ranking::passages(parts, |p| p.field == "transcript");
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].len(), 2);
    let alone = ranking::passages(parts, |p| {
        p.field == "transcript" && p.speaker.as_deref() == Some("Speaker B")
    });
    assert_eq!(alone[0].len(), 1);
    // Fields stay apart.
    assert_eq!(ranking::passages(parts, |_| true).len(), 3);
}

#[test]
fn windows_cover_every_word() {
    for length in [0, 1, 23, 24, 25, 36, 37, 500] {
        let windows: Vec<_> = ranking::windows(length).collect();
        assert_eq!(windows.last().map_or(0, |w| w.end), length);
        assert!(windows.iter().all(|w| !w.is_empty() && w.len() <= 24));
        for (i, w) in windows.iter().enumerate() {
            assert_eq!(w.start, i * ranking::STEP);
        }
    }
}

#[cfg(feature = "desktop")]
#[tokio::test]
#[ignore = "downloads the public English model, to XTALK_TEST_MODEL_DIR when set"]
async fn download_and_verify_model() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = std::env::var_os("XTALK_TEST_MODEL_DIR")
        .map_or_else(|| temporary.path().to_owned(), Into::into);
    std::fs::create_dir_all(&dir).unwrap();
    model::install(&dir).await.unwrap();
    assert!(model::Model::load(&dir).is_some());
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
    for query in ["zyqvdgpxtr", "medieval falconry gauntlets", "um"] {
        assert!(desktop::matches(&index, Some(&model), query, false).is_empty());
    }
}

/// The cutoff is a judgement about invented records and everyday queries. Rerun this
/// after changing the model, windows or cutoff, and read the printed counts.
#[test]
#[ignore = "requires verified Potion files in XTALK_TEST_MODEL_DIR"]
fn semantic_cutoff_separates_labelled_examples() {
    let dir = std::env::var_os("XTALK_TEST_MODEL_DIR").unwrap();
    let model = model::Model::load(Path::new(&dir)).unwrap();
    let data: Value = serde_json::from_str(include_str!("relevance.json")).unwrap();
    let records: Vec<_> = data["records"].as_object().unwrap().iter().collect();
    let queries = data["queries"].as_array().unwrap();
    let unrelated = data["unrelated"].as_array().unwrap();
    // One topic per dictation, then six topics in each long one.
    for (size, at_least, at_most) in [(1, 19, 8), (6, 19, 8)] {
        let mut index = history::Index::default();
        for (i, group) in records.chunks(size).enumerate() {
            let text: Vec<_> = group.iter().map(|r| r.1.as_str().unwrap()).collect();
            let mut e = Entry::new(i.to_string(), "microphone", "Example".into(), None, 1., 0);
            e.transcript = Some(text.join(" "));
            let mut d = history::Doc::dictation(e);
            desktop::prepare(&mut d, Some(&model), &|| false).unwrap();
            index.docs.insert(i.to_string(), d);
        }
        let find = |q: &Value| desktop::matches(&index, Some(&model), q.as_str().unwrap(), false);
        let (mut found, mut extra) = (0, 0);
        for q in queries {
            let home = records.iter().position(|r| *r.0 == q[1][0]).unwrap() / size;
            for hit in find(&q[0]) {
                if hit.id == home.to_string() {
                    found += 1;
                } else {
                    extra += 1;
                }
            }
        }
        let noise: usize = unrelated.iter().map(|q| find(q).len()).sum();
        println!(
            "{size} per record: found {found} of {}, extra {extra}, unrelated {noise}",
            queries.len()
        );
        assert!(found >= at_least && extra <= at_most && noise <= 1);
    }
    let vector = model.encode(&history::words("adopting a kitten"));
    let query = model.encode(&history::words("cats pets"));
    let exact: f32 = vector.iter().zip(&query).map(|(a, b)| a * b).sum();
    assert!((model::Packed::new(&vector).dot(&query) - exact).abs() < 0.01);
}
