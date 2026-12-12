//! Opt-in measurements of captured HTTP payloads, without GUI rendering or media I/O.
#![allow(clippy::indexing_slicing)]
use super::*;
use std::time::Instant;

#[cfg(unix)]
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn benchmark_payloads_and_http_paths_run_on_isolated_synthetic_inputs() {
    use std::io::{BufRead, Write};
    use std::os::unix::fs::PermissionsExt;
    const TEST: &str = "controller::benchmarks::benchmark_payloads_and_http_paths_run_on_isolated_synthetic_inputs";
    const SERVER: &str = "OSU_RADIO_TEST_BENCH_SERVER";
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    if std::env::var_os(SERVER).is_some() {
        let listener =
            std::net::TcpListener::bind(std::env::var("OSU_RADIO_SERVER_ADDRESS").unwrap())
                .unwrap();
        println!("\nlistening on http://{}", listener.local_addr().unwrap());
        std::io::stdout().flush().unwrap();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = String::new();
            let mut reader = std::io::BufReader::new(&mut stream);
            reader.read_line(&mut request).unwrap();
            for header in reader.lines() {
                if header.unwrap().is_empty() {
                    break;
                }
            }
            let url = reqwest::Url::parse(&format!(
                "http://fixture{}",
                request.split_whitespace().nth(1).unwrap()
            ))
            .unwrap();
            let query = url
                .query_pairs()
                .find(|(key, _)| key == "q")
                .unwrap()
                .1
                .into_owned();
            let index = ["rock", "rock hard", "星", "does-not-exist-zzzz", ""]
                .iter()
                .position(|expected| *expected == query)
                .unwrap();
            assert_eq!(
                url.path(),
                "/api/tracks",
                "unexpected benchmark path: {}",
                url.path()
            );
            let bytes = std::fs::read(format!("stage3-{profile}-tracks-{index}.json")).unwrap();
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("requests.jsonl")
                .unwrap();
            writeln!(log, "{}", serde_json::json!([url.path(), query])).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
            stream.write_all(&bytes).unwrap();
        }
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rich = serde_json::json!([
        {
            "audio_source_id": 10,
            "mods": null,
            "title": "Rock",
            "title_unicode": "曲",
            "artist": null,
            "artist_unicode": "作曲者",
            "cover_beatmap_id": 3,
            "difficulties": [
                {"beatmap_id": 1, "beatmap_set_id": 1, "difficulty_name": "Hard", "set_has_multiple_audio_sources": true},
                {"beatmap_id": 3, "beatmap_set_id": 1, "difficulty_name": "Easy", "set_has_multiple_audio_sources": true},
                {"beatmap_id": 4, "beatmap_set_id": 2, "difficulty_name": "Hard", "set_has_multiple_audio_sources": true}
            ]
        },
        {
            "audio_source_id": 20,
            "mods": null,
            "title": null,
            "title_unicode": null,
            "artist": null,
            "artist_unicode": null,
            "cover_beatmap_id": null,
            "difficulties": []
        },
        {
            "audio_source_id": 30,
            "mods": null,
            "title": null,
            "title_unicode": null,
            "artist": null,
            "artist_unicode": null,
            "cover_beatmap_id": null,
            "difficulties": [
                {"beatmap_id": 5, "beatmap_set_id": 2, "difficulty_name": null, "set_has_multiple_audio_sources": true}
            ]
        }
    ]);
    for (index, fixture) in [
        rich.clone(),
        serde_json::json!([rich[0], rich[1]]),
        serde_json::json!([rich[0], rich[2]]),
        serde_json::json!([]),
        rich,
    ]
    .into_iter()
    .enumerate()
    {
        if index == 0 {
            let rows: Vec<crate::models::LibraryTrack> =
                serde_json::from_value(fixture.clone()).unwrap();
            let tracks: Vec<_> = rows.into_iter().map(Track::from).collect();
            assert_eq!(
                tracks
                    .iter()
                    .map(|track| track.audio_source_id)
                    .collect::<Vec<_>>(),
                [10, 20, 30]
            );
            assert_eq!(tracks[0].title, "Rock");
            assert_eq!(tracks[0].subtitle, "作曲者 | Hard, Easy");
            assert_eq!(tracks[0].cover_beatmap_id, Some(3));
            assert_eq!(tracks[1].title, "Unknown title");
            assert_eq!(tracks[2].subtitle, "Unknown artist | Unknown difficulty");
        }
        std::fs::write(
            root.join(format!("stage3-{profile}-tracks-{index}.json")),
            serde_json::to_vec(&fixture).unwrap(),
        )
        .unwrap();
    }
    let executable = std::env::current_exe().unwrap();
    let server = root.join("server");
    std::fs::write(
        &server,
        format!(
            "#!/bin/sh\n{SERVER}=1 exec '{}' --exact '{TEST}' --nocapture\n",
            executable.to_str().unwrap().replace('\'', "'\\''")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o700)).unwrap();
    for (test, line_prefix, expected_lines) in [
        ("captured_client_timings", "query_index=", 5),
        ("controller_http_timings", "q=", 10),
    ] {
        let mut command = tokio::process::Command::new(&executable);
        command
            .args([
                "--exact",
                &format!("controller::benchmarks::{test}"),
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env_clear()
            .current_dir(root)
            .kill_on_drop(true)
            .env("RADIO_SEARCH_BENCH_DIR", root)
            .env("RADIO_SEARCH_BENCH_BINARY", &server)
            .env("RADIO_SEARCH_BENCH_WORKDIR", root);
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        let output = tokio::time::timeout(Duration::from_secs(30), command.output())
            .await
            .unwrap()
            .unwrap();
        assert!(
            output.status.success(),
            "{test}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
        let timings = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            timings
                .lines()
                .filter(|line| line.starts_with(line_prefix))
                .count(),
            expected_lines
        );
    }
    let requests: Vec<(String, String)> = std::fs::read_to_string(root.join("requests.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(requests.len(), 60);
    for query in ["rock", "rock hard", "星", "does-not-exist-zzzz", ""] {
        assert_eq!(
            requests
                .iter()
                .filter(|(actual_path, actual_query)| {
                    actual_path == "/api/tracks" && actual_query == query
                })
                .count(),
            12
        );
    }
}

#[test]
#[ignore = "requires RADIO_SEARCH_BENCH_DIR with stage3 HTTP payloads"]
fn captured_client_timings() {
    let directory = std::env::var("RADIO_SEARCH_BENCH_DIR").unwrap();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    for index in 0..5 {
        let file = format!("stage3-{profile}-tracks-{index}.json");
        let bytes = std::fs::read(format!("{directory}/{file}")).unwrap();
        let mut results = Vec::new();
        for sample in 0..6 {
            let start = Instant::now();
            let rows: Vec<crate::models::LibraryTrack> = serde_json::from_slice(&bytes).unwrap();
            let decode = start.elapsed();
            let start = Instant::now();
            let tracks: Vec<_> = rows.into_iter().map(Track::from).collect();
            let conversion = start.elapsed();
            let mut controller = Controller::new(
                ServerOptions::default(),
                Arc::new(|event| {
                    std::hint::black_box(event);
                }),
            );
            let start = Instant::now();
            controller.replace_tracks(tracks, true);
            let update = start.elapsed();
            if sample != 0 {
                results.push((
                    decode.as_secs_f64() * 1000.,
                    conversion.as_secs_f64() * 1000.,
                    update.as_secs_f64() * 1000.,
                ));
            }
        }
        let mut decode: Vec<_> = results.iter().map(|r| r.0).collect();
        let mut conversion: Vec<_> = results.iter().map(|r| r.1).collect();
        let mut update: Vec<_> = results.iter().map(|r| r.2).collect();
        decode.sort_by(f64::total_cmp);
        conversion.sort_by(f64::total_cmp);
        update.sort_by(f64::total_cmp);
        eprintln!(
            "query_index={index} decode_ms={:.3} conversion_ms={:.3} controller_ms={:.3}",
            decode[2], conversion[2], update[2]
        );
    }
}

/// Actual HTTP -> decode -> mapping -> controller notification, with and without debounce.
/// Set the selected database URL explicitly to a disposable backup; Linux children skip dotenv.
#[tokio::test]
#[ignore = "requires RADIO_SEARCH_BENCH_BINARY and RADIO_SEARCH_BENCH_WORKDIR"]
async fn controller_http_timings() {
    let options = ServerOptions {
        binary: Some(
            std::env::var_os("RADIO_SEARCH_BENCH_BINARY")
                .unwrap()
                .into(),
        ),
        working_directory: Some(
            std::env::var_os("RADIO_SEARCH_BENCH_WORKDIR")
                .unwrap()
                .into(),
        ),
        ..ServerOptions::default()
    };
    let session = Session::start(options.clone()).await.unwrap();
    let mut controller = Controller::new(
        options,
        Arc::new(|event| {
            std::hint::black_box(event);
        }),
    );
    controller.session = Some(session);
    for query in ["rock", "rock hard", "星", "does-not-exist-zzzz", ""] {
        for debounce in [false, true] {
            let delay = if debounce {
                Duration::from_millis(200)
            } else {
                Duration::ZERO
            };
            let mut samples = Vec::new();
            for sample in 0..6 {
                controller.library.query = query.into();
                let start = Instant::now();
                controller.load_library(delay, false);
                let completion = controller.tasks.join_next().await.unwrap().unwrap();
                controller.complete(completion);
                assert!(controller.library.status.retry.is_none());
                if sample != 0 {
                    samples.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "q={query:?} debounce={debounce} controller_http_ms={:.3}",
                samples[2]
            );
        }
    }
    controller.session.take().unwrap().shutdown().await.unwrap();
}
