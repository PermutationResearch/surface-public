//! Steps one after the other, as the runner takes them.
#![allow(dead_code)] // Each test file uses its own part of this.
use crate::common::{no_stop, Phones, Scripted};
use std::{sync::Arc, time::Duration};
use surface_agent::{
    model::{Model, Question},
    sight::{Eyes, Finder, Reader},
    step::{step, Context, Out, State, Status, Usage},
    store::{Event, Note},
    surface::{Picture, Surface},
    Fail,
};

/// A scripted model whose numbers are the phone's own.
pub struct Plain(pub Scripted);

impl Model for Plain {
    fn vision(&self) -> bool {
        self.0.vision()
    }
    fn ask(&self, question: Question) -> Result<(serde_json::Value, Usage), Fail> {
        self.0.ask(question)
    }
    fn place(&self, _: &Picture, x: i64, y: i64) -> (i64, i64) {
        (x, y)
    }
}

/// The phone P1, claimed by the agent `a`, and all that goes into its next step.
pub struct Steps {
    pub phones: Phones,
    pub surface: Arc<Surface>,
    pub goal: String,
    pub past: Vec<Event>,
    pub state: State,
    pub fast: Option<Arc<Scripted>>,
    pub reader: Option<Reader>,
    pub eyes: Option<Eyes>,
    pub finder: Option<Finder>,
    pub settle: Duration,
    pub asks: bool,
    pub ask_every: bool,
}

pub fn past(text: &str, outcome: &str) -> Event {
    Event {
        n: 0,
        at: 0,
        kind: "step".into(),
        text: text.into(),
        outcome: Some(outcome.into()),
    }
}

impl Steps {
    pub fn new(goal: &str) -> Steps {
        let phones = Phones::new(&["P1"]);
        phones
            .surface
            .claim("P1", "a", 60, &no_stop())
            .expect("a claim");
        Steps {
            surface: Arc::clone(&phones.surface),
            phones,
            goal: goal.into(),
            past: vec![],
            state: State::default(),
            fast: None,
            reader: None,
            eyes: None,
            finder: None,
            settle: Duration::from_millis(1),
            asks: true,
            ask_every: true,
        }
    }

    /// One step, which is not remembered.
    pub fn step(&self, model: &dyn Model) -> Result<(Out, State, Usage), Fail> {
        let stop = no_stop();
        let notes = |_: &str| Ok(Vec::<Note>::new());
        let mut begin = |_: &str, _: &State| Ok(true);
        let context = Context {
            goal: &self.goal,
            past: &self.past,
            approved: None,
            asks: self.asks,
            surface: &self.surface,
            model,
            fast: self.fast.as_deref().map(|fast| fast as &dyn Model),
            reader: self.reader.as_ref(),
            eyes: self.eyes.as_ref(),
            finder: self.finder.as_ref(),
            serial: "P1",
            agent: "a",
            stop: &stop,
            settle: self.settle,
            ask_every: self.ask_every,
            notes_for: &notes,
        };
        step(&context, self.state.clone(), &mut begin)
    }

    /// One step, which the next one knows of.
    pub fn go(&mut self, model: &dyn Model) -> Out {
        let (out, state, _) = self.step(model).expect("a step");
        self.state = state;
        if let Out::Step { text, outcome } = &out {
            self.past.push(past(text, outcome));
        }
        out
    }
}

/// The text and the outcome of a step.
pub fn taken(out: &Out) -> (&str, &str) {
    match out {
        Out::Step { text, outcome } => (text, outcome),
        other => panic!("no step was taken: {other:?}"),
    }
}

/// The result or the reason of a task that stops at this status.
pub fn ended(out: &Out, status: Status) -> &str {
    match out {
        Out::End(is, text) if *is == status => text,
        other => panic!("the task did not end as {status:?}: {other:?}"),
    }
}

pub fn proposed(out: &Out) -> &serde_json::Value {
    match out {
        Out::Propose { proposal, .. } => proposal,
        other => panic!("nothing was proposed: {other:?}"),
    }
}
