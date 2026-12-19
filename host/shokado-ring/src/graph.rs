//! A pass graph of named buffers, checked before any pass runs.
//!
//! Buffers have four kinds. An input comes from the host, and no pass
//! writes it. A state buffer persists across frames and edits. A feedback
//! buffer is Goose's ping-pong pair (`Gpu::feedback`): passes read
//! `name@prev`, the last frame's output, and write `name@next`. A scratch
//! buffer lives for one frame.
//!
//! Only a feedback `@prev` read crosses frames. Every other read takes a
//! value that a pass wrote earlier in the same frame, or a buffer no pass
//! writes. So the same-frame edges must have no cycle, and the declared
//! pass order must put a producer before its consumers.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufKind {
    Input,
    State,
    Feedback,
    Scratch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufDecl {
    pub name: String,
    pub kind: BufKind,
}

impl BufDecl {
    pub fn new(name: &str, kind: BufKind) -> BufDecl {
        BufDecl {
            name: name.to_string(),
            kind,
        }
    }
}

/// A pass reads and writes buffers by name. A feedback buffer is named
/// with a port: `name@prev` or `name@next`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassDecl {
    pub name: String,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
}

impl PassDecl {
    pub fn new(name: &str, reads: &[&str], writes: &[&str]) -> PassDecl {
        PassDecl {
            name: name.to_string(),
            reads: reads.iter().map(|r| r.to_string()).collect(),
            writes: writes.iter().map(|w| w.to_string()).collect(),
        }
    }

    fn writes(&self, r: &str) -> bool {
        self.writes.iter().any(|w| w == r)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassGraph {
    pub buffers: Vec<BufDecl>,
    pub passes: Vec<PassDecl>,
}

/// Pass `from` writes `buffer` and pass `to` reads it. A feedback edge
/// crosses to the next frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: usize,
    pub to: usize,
    pub buffer: String,
    pub feedback: bool,
}

/// The edges, and a pass order that puts each producer before its
/// consumers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphCheck {
    pub edges: Vec<GraphEdge>,
    pub order: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// An empty buffer name, or one with `@` in it.
    BadBuffer {
        at: usize,
        name: String,
    },
    DuplicateBuffer {
        at: usize,
        name: String,
    },
    /// A pass names a buffer nobody declared.
    UnknownBuffer {
        pass: usize,
        name: String,
    },
    /// A feedback buffer named without `@prev` or `@next`.
    FeedbackPort {
        pass: usize,
        name: String,
    },
    /// A port on a buffer that is not a feedback pair.
    FeedbackUndeclared {
        pass: usize,
        name: String,
    },
    /// Only `@next` may be written.
    FeedbackWritePrev {
        pass: usize,
        name: String,
    },
    /// No pass may write a host input.
    InputWritten {
        pass: usize,
        name: String,
    },
    /// No pass writes this feedback pair's `@next`.
    FeedbackUnwritten {
        name: String,
    },
    /// No pass writes this scratch buffer.
    MissingProducer {
        name: String,
    },
    /// Same-frame edges form a cycle through these passes.
    Cycle {
        first: usize,
        passes: Vec<String>,
    },
    /// The pass reads a buffer that only a later pass writes.
    ConsumerBeforeProducer {
        pass: usize,
        name: String,
    },
}

impl GraphError {
    /// The fault code that the Lina kit gives for the same graph.
    pub fn code(&self) -> &'static str {
        match self {
            GraphError::BadBuffer { .. } => "bad_buffer",
            GraphError::DuplicateBuffer { .. } => "duplicate_buffer",
            GraphError::UnknownBuffer { .. } => "unknown_buffer",
            GraphError::FeedbackPort { .. } => "feedback_port",
            GraphError::FeedbackUndeclared { .. } => "feedback_undeclared",
            GraphError::FeedbackWritePrev { .. } => "feedback_write_prev",
            GraphError::InputWritten { .. } => "input_written",
            GraphError::FeedbackUnwritten { .. } => "feedback_unwritten",
            GraphError::MissingProducer { .. } => "missing_producer",
            GraphError::Cycle { .. } => "cycle",
            GraphError::ConsumerBeforeProducer { .. } => "consumer_before_producer",
        }
    }
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GraphError::BadBuffer { at, name } => {
                write!(f, "buffer {} has a bad name `{}`", at, name)
            }
            GraphError::DuplicateBuffer { at, name } => {
                write!(f, "buffer {} declares `{}` again", at, name)
            }
            GraphError::UnknownBuffer { pass, name } => {
                write!(f, "pass {} names `{}`, which is not declared", pass, name)
            }
            GraphError::FeedbackPort { pass, name } => {
                write!(
                    f,
                    "pass {} names feedback pair `{}` without @prev or @next",
                    pass, name
                )
            }
            GraphError::FeedbackUndeclared { pass, name } => {
                write!(
                    f,
                    "pass {} names `{}`, but that buffer is not a feedback pair",
                    pass, name
                )
            }
            GraphError::FeedbackWritePrev { pass, name } => {
                write!(
                    f,
                    "pass {} writes `{}`; only @next may be written",
                    pass, name
                )
            }
            GraphError::InputWritten { pass, name } => {
                write!(f, "pass {} writes host input `{}`", pass, name)
            }
            GraphError::FeedbackUnwritten { name } => write!(f, "no pass writes `{}`", name),
            GraphError::MissingProducer { name } => {
                write!(f, "no pass writes scratch buffer `{}`", name)
            }
            GraphError::Cycle { passes, .. } => {
                write!(f, "passes {} form a cycle", passes.join(", "))
            }
            GraphError::ConsumerBeforeProducer { pass, name } => {
                write!(
                    f,
                    "pass {} reads `{}` before any pass writes it",
                    pass, name
                )
            }
        }
    }
}

impl std::error::Error for GraphError {}

/// The buffer name without its port.
fn ref_base(r: &str) -> &str {
    r.split('@').next().unwrap_or("")
}

/// The port: `prev`, `next`, or empty.
fn ref_port(r: &str) -> &str {
    r.split('@').nth(1).unwrap_or("")
}

impl PassGraph {
    fn kind(&self, name: &str) -> Option<BufKind> {
        self.buffers.iter().find(|b| b.name == name).map(|b| b.kind)
    }

    fn check_ref(&self, pass: usize, r: &str, write: bool) -> Result<(), GraphError> {
        let name = r.to_string();
        let port = ref_port(r);
        let kind = match self.kind(ref_base(r)) {
            Some(kind) if r.split('@').count() <= 2 => kind,
            _ => return Err(GraphError::UnknownBuffer { pass, name }),
        };
        if kind == BufKind::Feedback && port != "prev" && port != "next" {
            return Err(GraphError::FeedbackPort { pass, name });
        }
        if kind != BufKind::Feedback && !port.is_empty() {
            return Err(GraphError::FeedbackUndeclared { pass, name });
        }
        if write && port == "prev" {
            return Err(GraphError::FeedbackWritePrev { pass, name });
        }
        if write && kind == BufKind::Input {
            return Err(GraphError::InputWritten { pass, name });
        }
        Ok(())
    }

    // r[impl bento.ring.topology]
    /// Checks the graph in the same order as the Lina kit's `graph_check`.
    pub fn check(&self) -> Result<GraphCheck, GraphError> {
        let mut names: Vec<&str> = Vec::new();
        for (at, b) in self.buffers.iter().enumerate() {
            if b.name.is_empty() || b.name.contains('@') {
                return Err(GraphError::BadBuffer {
                    at,
                    name: b.name.clone(),
                });
            }
            if names.contains(&b.name.as_str()) {
                return Err(GraphError::DuplicateBuffer {
                    at,
                    name: b.name.clone(),
                });
            }
            names.push(&b.name);
        }
        for (i, p) in self.passes.iter().enumerate() {
            for r in &p.reads {
                self.check_ref(i, r, false)?;
            }
            for w in &p.writes {
                self.check_ref(i, w, true)?;
            }
        }
        for b in &self.buffers {
            let wanted = match b.kind {
                BufKind::Feedback => format!("{}@next", b.name),
                BufKind::Scratch => b.name.clone(),
                BufKind::Input | BufKind::State => continue,
            };
            if !self.passes.iter().any(|p| p.writes(&wanted)) {
                return Err(match b.kind {
                    BufKind::Feedback => GraphError::FeedbackUnwritten { name: wanted },
                    _ => GraphError::MissingProducer { name: wanted },
                });
            }
        }
        // Edges: same-frame producer to consumer, and feedback next to prev.
        let mut edges = Vec::new();
        for (i, p) in self.passes.iter().enumerate() {
            for r in &p.reads {
                let feedback = ref_port(r) == "prev";
                let wanted = if feedback {
                    format!("{}@next", ref_base(r))
                } else {
                    r.clone()
                };
                for (j, q) in self.passes.iter().enumerate() {
                    if j != i && q.writes(&wanted) {
                        edges.push(GraphEdge {
                            from: j,
                            to: i,
                            buffer: r.clone(),
                            feedback,
                        });
                    }
                }
            }
        }
        // Kahn's order over the same-frame edges: a pass is ready when every
        // pass it reads from is done. A pass left over is in a cycle.
        let n = self.passes.len();
        let mut order: Vec<usize> = Vec::new();
        let mut moved = true;
        while moved {
            moved = false;
            for i in 0..n {
                let ready = !edges
                    .iter()
                    .any(|e| !e.feedback && e.to == i && !order.contains(&e.from));
                if !moved && !order.contains(&i) && ready {
                    order.push(i);
                    moved = true;
                }
            }
        }
        if order.len() < n {
            let stuck: Vec<usize> = (0..n).filter(|i| !order.contains(i)).collect();
            return Err(GraphError::Cycle {
                first: stuck[0],
                passes: stuck.iter().map(|&i| self.passes[i].name.clone()).collect(),
            });
        }
        // The declared order: a read follows a writer of that buffer.
        for (i, p) in self.passes.iter().enumerate() {
            for r in &p.reads {
                if ref_port(r) == "prev" || p.writes(r) {
                    continue;
                }
                let earlier = self.passes[..i].iter().any(|q| q.writes(r));
                let later = self.passes[i + 1..].iter().any(|q| q.writes(r));
                if later && !earlier {
                    return Err(GraphError::ConsumerBeforeProducer {
                        pass: i,
                        name: r.clone(),
                    });
                }
            }
        }
        Ok(GraphCheck { edges, order })
    }
}

// r[impl bento.ring.feedback]
/// The physical buffer behind a reference in frame `frame`, as Goose's
/// `physName` names it: `x@next` is `x#(frame mod 2)` and `x@prev` is the
/// other one, so frame `f + 1` reads what frame `f` wrote.
pub fn phys_name(r: &str, frame: u64) -> String {
    match ref_port(r) {
        "next" => format!("{}#{}", ref_base(r), frame % 2),
        "prev" => format!("{}#{}", ref_base(r), (frame + 1) % 2),
        _ => r.to_string(),
    }
}

/// One pass binding in one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysBind {
    pub pass: usize,
    pub buffer: String,
    pub phys: String,
    pub write: bool,
}

/// Every binding of every pass in frame `frame`, in pass order: reads,
/// then writes.
pub fn frame_binds(g: &PassGraph, frame: u64) -> Vec<PhysBind> {
    let mut out = Vec::new();
    for (pass, p) in g.passes.iter().enumerate() {
        for (refs, write) in [(&p.reads, false), (&p.writes, true)] {
            for r in refs {
                out.push(PhysBind {
                    pass,
                    buffer: r.clone(),
                    phys: phys_name(r, frame),
                    write,
                });
            }
        }
    }
    out
}

/// The physical buffers that persist from frame to frame: inputs, state,
/// and both halves of each feedback pair.
pub fn persistent_buffers(g: &PassGraph) -> Vec<String> {
    let mut out = Vec::new();
    for b in &g.buffers {
        match b.kind {
            BufKind::Feedback => {
                out.push(format!("{}#0", b.name));
                out.push(format!("{}#1", b.name));
            }
            BufKind::Input | BufKind::State => out.push(b.name.clone()),
            BufKind::Scratch => {}
        }
    }
    out
}
