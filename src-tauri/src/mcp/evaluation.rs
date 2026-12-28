//! Fixed, invented queries. Each row has one relevant record and a hard negative.
use super::*;
use std::time::Instant;

// Relevant text, competing sense, direct query, paraphrase, indirect query.
const CASES: &[[&str; 5]] = &[
    [
        "The job listing offers remote work for engineers with flexible hours and a salary.",
        "Push the work from this local branch to the remote repository and check the build.",
        "remote work job",
        "working from home",
        "flexible employment",
    ],
    [
        "The bank approved our loan to buy a house with monthly payments.",
        "We walked along the river bank by the old house after lunch.",
        "bank house loan",
        "mortgage approval",
        "home financing",
    ],
    [
        "Our apple tree has ripe fruit and needs pruning in the orchard.",
        "The Apple computer needs a new battery before we start the family tree project.",
        "apple tree fruit",
        "harvesting apples",
        "garden trees",
    ],
    [
        "The baseball coach scheduled batting practice for the entire team.",
        "The coach to the airport was late so the team missed the plane.",
        "baseball team coach",
        "sports training",
        "playing ball",
    ],
    [
        "Patch the security bug in the software before releasing the application.",
        "A bug ate the vegetables in our garden patch despite the new security fence.",
        "software bug patch",
        "fixing code defects",
        "computer vulnerability",
    ],
    [
        "The violin bow needs fresh hair before the orchestra concert.",
        "The ship hit a fresh wave and water washed over the bow.",
        "violin bow concert",
        "classical music",
        "string instruments",
    ],
    [
        "The court heard the legal appeal and the judge overturned the sentence.",
        "The tennis court has great appeal but the spectators cannot hear the score.",
        "court legal appeal",
        "trial verdict",
        "lawyer lawsuit",
    ],
    [
        "The doctor prescribed medicine for my cold and persistent cough.",
        "The cold winter air froze the medicine delivery truck overnight.",
        "cold cough medicine",
        "treating flu symptoms",
        "illness treatment",
    ],
    // Held out from tuning.
    [
        "We booked a flight to the capital city for the museum tour.",
        "The business needs more capital to open a shop in the city.",
        "capital city tour",
        "travel sightseeing",
        "vacation abroad",
    ],
    [
        "The dog trainer taught our puppy to sit and stay at the park.",
        "The personal trainer told me to stay fit by running in the park.",
        "puppy trainer park",
        "canine obedience",
        "pet lessons",
    ],
    [
        "The battery charge is low so plug the phone into the wall.",
        "The store will charge a low fee for orders placed by phone.",
        "phone battery charge",
        "mobile power supply",
        "recharging devices",
    ],
    [
        "The kitchen sink drain is blocked and the plumber needs to replace a pipe.",
        "The heavy pipe will sink if we drop it while repairing the boat.",
        "sink drain plumber",
        "clogged plumbing",
        "water leak repair",
    ],
];

fn evaluate(model: Option<model::Model>) {
    let enabled = model.is_some();
    let mut index = history::Index {
        model,
        ..Default::default()
    };
    for (i, row) in CASES.iter().enumerate() {
        for (j, text) in row[..2].iter().enumerate() {
            let id = format!("{i:02}-{j}");
            let mut e = Entry::new(id.clone(), "microphone", "Synthetic".into(), None, 1., 0);
            e.created = "2026-01-01T12:00:00Z".into();
            e.transcript = Some(text.to_string());
            index.docs.insert(id, history::Doc::dictation(e));
        }
    }
    // Hard negatives are newer. Recency should break genuine ties only.
    for (id, d) in &mut index.docs {
        if id.ends_with("-1") {
            d.date = Some("2026-01-02T12:00:00Z".into());
        }
    }
    let mut extra = meeting(
        "Editing",
        None,
        &[(
            "A",
            "Rewrite the opening chapter to improve the dialogue and pacing.",
        )],
    );
    extra.id = "writing".into();
    index.docs.extend(index_of(vec![extra]).docs);
    let noise = serde_json::from_str::<Value>(include_str!("relevance.json")).unwrap()["unrelated"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| {
            search(&mut index, json!({"topic":q}))["matches"]
                .as_u64()
                .unwrap()
        })
        .sum::<u64>();
    println!("model={enabled} unrelated matches={noise}");
    assert!(noise <= if enabled { 2 } else { 0 });
    // Recall prompts should rank the same evidence as their short topic.
    let mut first = 0;
    let mut stable = 0;
    let mut total = 0;
    for (i, row) in CASES.iter().enumerate() {
        let topic = row[2];
        let short = search(&mut index, json!({"topic": topic}));
        for question in [
            format!("Could you find the recording where I mentioned {topic}?"),
            format!("Remind me what we discussed about {topic}"),
            format!("Did we ever talk about {topic}?"),
            format!("Show me the notes on {topic} please"),
        ] {
            let response = search(&mut index, json!({"topic": question}));
            first += usize::from(response["results"][0]["id"] == format!("{i:02}-0"));
            stable += usize::from(response == short);
            total += 1;
        }
    }
    println!("model={enabled} recall prompts first={first} identical={stable} n={total}");
    assert_eq!((first, stable), (total, total));
    for transcript in [false, true] {
        for (split, range) in [("development", 0..8), ("held-out", 8..12)] {
            let mut first = 0;
            let mut five = 0;
            let mut direct = 0;
            let mut ranks = vec![];
            for i in range {
                let pairs = [
                    "remote work",
                    "house bank",
                    "apple tree",
                    "coach team",
                    "security patch",
                    "bow fresh",
                    "court appeal",
                    "cold medicine",
                    "capital city",
                    "trainer park",
                    "charge phone",
                    "sink pipe",
                ];
                for (j, q) in CASES[i][2..].iter().chain([&pairs[i]]).enumerate() {
                    let topic = if j == 1 {
                        format!("what did I say about {q}")
                    } else {
                        q.to_string()
                    };
                    let mut args = json!({"topic":topic,"limit":5});
                    if transcript {
                        args["filter"] = json!({"field":"transcript"});
                    }
                    let results = search(&mut index, args);
                    let rank = results["results"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .position(|h| h["id"] == format!("{i:02}-0"))
                        .map_or(0, |p| p + 1);
                    ranks.push(rank);
                    first += usize::from(rank == 1);
                    five += usize::from(rank > 0);
                    direct += usize::from(j == 0 && rank == 1);
                }
            }
            assert_eq!(direct, ranks.len() / 4, "all direct disambiguation queries");
            if enabled {
                assert!(five >= ranks.len() - 1 && first * 5 >= ranks.len() * 4);
            }
            println!("model={enabled} transcript={transcript} {split} direct={direct} first={first} five={five} n={} ranks={ranks:?}",ranks.len());
        }
    }
}
#[test]
fn literal_ranking() {
    evaluate(None)
}
#[test]
#[ignore = "requires verified local model"]
fn semantic_ranking() {
    evaluate(Some(
        model::Model::load(Path::new(
            &std::env::var_os("XTALK_TEST_MODEL_DIR").unwrap(),
        ))
        .unwrap(),
    ))
}

#[test]
#[ignore = "large synthetic cold and warm measurement"]
fn library_latency() {
    let (dir, mut db) = history(&[]);
    let root = dir.path();
    let host = access::Host::new(root);
    host.db()
        .unwrap()
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,1)")
        .unwrap();
    let tx = db.transaction().unwrap();
    for i in 0..10000 {
        add(
            &tx,
            &format!("entry-{i}"),
            "Example",
            CASES[i % CASES.len()][0],
        );
    }
    tx.commit().unwrap();
    std::fs::create_dir(root.join("meetings")).unwrap();
    let db = Connection::open(root.join("meetings/meetings.sqlite3")).unwrap();
    db.execute_batch(include_str!("../../migrations/meetings/001.sql"))
        .unwrap();
    for i in 0..100 {
        let m = meeting("Example", None, &[("A", CASES[i % CASES.len()][1]); 40]);
        db.execute(
            "INSERT INTO meetings VALUES(?1,'',0,?2)",
            [&m.id, &serde_json::to_string(&m).unwrap()],
        )
        .unwrap();
    }
    for enable in [false, true] {
        if enable {
            let Some(path) = std::env::var_os("XTALK_TEST_MODEL_DIR") else {
                continue;
            };
            for file in ["model.safetensors", "vocab.txt"] {
                std::fs::copy(Path::new(&path).join(file), root.join("mcp").join(file)).unwrap();
            }
        }
        for (name, args) in [
            ("search_history", json!({"topic":"remote work job"})),
            ("history_stats", json!({"phrase":"bank"})),
            ("history_overview", json!({})),
        ] {
            let mut index = history::Index::default();
            for temp in ["cold", "warm"] {
                let now = Instant::now();
                let result = call(
                    &mut index,
                    root,
                    "test",
                    &json!({"name":name,"arguments":args}),
                )
                .unwrap();
                println!(
                    "model={enable} {name} {temp} {}ms bytes={}",
                    now.elapsed().as_millis(),
                    result.to_string().len()
                );
            }
        }
    }
}
