use std::fs;
use std::path::PathBuf;

use hail_core::call_model::{CallModel, Config};

use crate::text::{dump, error_name, parse_input, render_action};

fn fixtures() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/call_model");
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "replay"))
        .collect();
    files.sort();
    files
}

struct Step {
    number: usize,
    input: String,
    actions: Vec<String>,
    error: Option<String>,
    state: Option<String>,
}

fn parse(text: &str) -> (usize, Vec<Step>) {
    let mut lines = 2;
    let mut steps: Vec<Step> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (tag, rest) = line.split_at(1);
        let rest = rest.trim().to_owned();
        match tag {
            "@" => lines = rest.parse().unwrap(),
            ">" => steps.push(Step {
                number: index + 1,
                input: rest,
                actions: Vec::new(),
                error: None,
                state: None,
            }),
            "<" => steps.last_mut().unwrap().actions.push(rest),
            "!" => steps.last_mut().unwrap().error = Some(rest),
            "=" => steps.last_mut().unwrap().state = Some(rest),
            other => panic!("line {}: unknown tag {other}", index + 1),
        }
    }
    (lines, steps)
}

fn run(name: &str, text: &str) {
    let (lines, steps) = parse(text);
    let mut model = CallModel::new(Config::new(lines).unwrap());
    for step in steps {
        let place = format!("{name}:{}: {}", step.number, step.input);
        let outcome = model.apply(parse_input(&step.input));
        match (outcome, &step.error) {
            (Ok(actions), None) => {
                let rendered: Vec<String> = actions.iter().map(render_action).collect();
                assert_eq!(rendered, step.actions, "{place}: actions");
            }
            (Err(error), Some(expected)) => {
                assert_eq!(error_name(&error), expected, "{place}: error");
                assert!(step.actions.is_empty(), "{place}: actions with an error");
            }
            (Ok(actions), Some(expected)) => {
                panic!("{place}: expected error {expected}, got {actions:?}")
            }
            (Err(error), None) => panic!("{place}: unexpected error {error}"),
        }
        if let Some(expected) = &step.state {
            assert_eq!(&dump(&model), expected, "{place}: state");
        }
        assert_eq!(model.invariant_violation(), None, "{place}: invariant");
    }
}

#[test]
fn recorded_sequences_replay_to_the_recorded_actions_and_states() {
    let files = fixtures();
    assert!(files.len() >= 8, "fixtures are missing");
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        run(&name, &fs::read_to_string(&path).unwrap());
    }
}

#[test]
fn replaying_a_sequence_twice_gives_identical_results() {
    for path in fixtures() {
        let text = fs::read_to_string(&path).unwrap();
        let (lines, steps) = parse(&text);
        let play = || {
            let mut model = CallModel::new(Config::new(lines).unwrap());
            let mut trace = Vec::new();
            for step in &steps {
                let outcome = model.apply(parse_input(&step.input));
                trace.push(format!("{outcome:?}|{}", dump(&model)));
            }
            trace
        };
        assert_eq!(play(), play());
    }
}
