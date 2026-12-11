//! A small proof kernel for machine-checked artifacts embedded in Nina pages.
//!
//! The kernel checks a practical subset of the classical Metamath database
//! format. It has one inference rule: substitution. Everything that produces
//! a proof is untrusted because this crate re-checks every step before a
//! theorem enters the database.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

/// A math expression, including its typecode as the first token.
pub type Expression = Vec<String>;

/// A proof as data.
///
/// `Normal` is the whitespace-separated label list of classical Metamath.
/// `Compressed` is Metamath's compressed proof format: a label list plus the
/// concatenated proof script without the surrounding parentheses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    Normal(Vec<String>),
    Compressed { labels: Vec<String>, script: String },
}

impl Proof {
    /// Builds a normal proof from label-like strings.
    pub fn normal<I, S>(steps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::Normal(
            steps
                .into_iter()
                .map(|step| step.as_ref().to_owned())
                .collect(),
        )
    }

    /// Builds a compressed proof from referenced labels and a proof script.
    pub fn compressed<I, S>(labels: I, script: &str) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::Compressed {
            labels: labels
                .into_iter()
                .map(|label| label.as_ref().to_owned())
                .collect(),
            script: script.to_owned(),
        }
    }
}

/// One proof artifact named by a manifest.
///
/// The artifact bytes are deliberately not inline in this metadata format. A
/// page carries them as a separate resource and uses `sha256` to bind the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofArtifact {
    /// Stable local name for the artifact (`identity-mm`, for example).
    pub id: String,
    /// Artifact language. The only implemented language is `metamath-mm`.
    pub format: String,
    /// Lowercase hexadecimal SHA-256 of the exact artifact bytes.
    pub sha256: String,
}

/// One page claim and the theorem inside an artifact that is meant to prove it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofClaim {
    /// Stable claim identifier used by the page and by user interfaces.
    pub id: String,
    /// The artifact carrying the proof.
    pub artifact: String,
    /// The theorem label inside that artifact.
    pub theorem: String,
}

/// The machine-readable contract between a page and its proof artifacts.
///
/// Canonical text form, one whitespace-separated record per line:
///
/// ```text
/// nina-proof-manifest/1
/// artifact <artifact-id> metamath-mm sha256:<64 lowercase hex chars>
/// claim <claim-id> <artifact-id> <theorem-label>
/// ```
///
/// Lines may appear in any order after the version line. The format rejects
/// duplicate ids, unknown artifact references, malformed hashes, unknown
/// artifact languages and trailing fields. It carries no artifact bytes; that
/// keeps the metadata small enough for page properties while the artifact can
/// use the storage medium best suited to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProofManifest {
    pub artifacts: Vec<ProofArtifact>,
    pub claims: Vec<ProofClaim>,
}

impl ProofManifest {
    /// Parses canonical manifest text.
    pub fn parse(source: &str) -> Result<Self> {
        let mut lines = source.lines();
        if lines.next() != Some("nina-proof-manifest/1") {
            return Err(Error::Manifest(
                "first line must be `nina-proof-manifest/1`".to_owned(),
            ));
        }
        let mut manifest = Self::default();
        for (number, line) in lines.enumerate() {
            let number = number + 2;
            if line.trim().is_empty() {
                continue;
            }
            if line != line.trim() {
                return Err(Error::Manifest(format!(
                    "line {number} has leading or trailing whitespace"
                )));
            }
            let fields: Vec<&str> = line.split(' ').collect();
            match fields.as_slice() {
                ["artifact", id, format, hash] => {
                    validate_manifest_id(id, "artifact id", number)?;
                    if *format != "metamath-mm" {
                        return Err(Error::Manifest(format!(
                            "line {number}: unsupported artifact format `{format}`"
                        )));
                    }
                    let Some(hex) = hash.strip_prefix("sha256:") else {
                        return Err(Error::Manifest(format!(
                            "line {number}: artifact hash must start with `sha256:`"
                        )));
                    };
                    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                        return Err(Error::Manifest(format!(
                            "line {number}: sha256 must be 64 lowercase hex characters"
                        )));
                    }
                    if manifest.artifacts.iter().any(|artifact| artifact.id == *id) {
                        return Err(Error::Manifest(format!(
                            "line {number}: duplicate artifact id `{id}`"
                        )));
                    }
                    manifest.artifacts.push(ProofArtifact {
                        id: (*id).to_owned(),
                        format: (*format).to_owned(),
                        sha256: hex.to_owned(),
                    });
                }
                ["claim", id, artifact, theorem] => {
                    validate_manifest_id(id, "claim id", number)?;
                    validate_manifest_id(artifact, "artifact reference", number)?;
                    validate_label(theorem).map_err(|error| {
                        Error::Manifest(format!("line {number}: invalid theorem label: {error}"))
                    })?;
                    if manifest.claims.iter().any(|claim| claim.id == *id) {
                        return Err(Error::Manifest(format!(
                            "line {number}: duplicate claim id `{id}`"
                        )));
                    }
                    manifest.claims.push(ProofClaim {
                        id: (*id).to_owned(),
                        artifact: (*artifact).to_owned(),
                        theorem: (*theorem).to_owned(),
                    });
                }
                _ => {
                    return Err(Error::Manifest(format!(
                        "line {number}: expected an artifact or claim record"
                    )))
                }
            }
        }
        for claim in &manifest.claims {
            if !manifest.artifacts.iter().any(|artifact| artifact.id == claim.artifact) {
                return Err(Error::Manifest(format!(
                    "claim `{}` references unknown artifact `{}`",
                    claim.id, claim.artifact
                )));
            }
        }
        Ok(manifest)
    }

    /// Renders canonical manifest text. Artifacts first, then claims.
    pub fn render(&self) -> String {
        let mut out = String::from("nina-proof-manifest/1\n");
        for artifact in &self.artifacts {
            out.push_str(&format!(
                "artifact {} {} sha256:{}\n",
                artifact.id, artifact.format, artifact.sha256
            ));
        }
        for claim in &self.claims {
            out.push_str(&format!(
                "claim {} {} {}\n",
                claim.id, claim.artifact, claim.theorem
            ));
        }
        out
    }
}

fn validate_manifest_id(id: &str, what: &str, line: usize) -> Result<()> {
    if !id.is_empty()
        && id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':')
        })
    {
        Ok(())
    } else {
        Err(Error::Manifest(format!(
            "line {line}: invalid {what} `{id}`"
        )))
    }
}

/// Errors reported by the parser and verifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Parse(String),
    InvalidSymbol(String),
    InvalidLabel(String),
    InvalidStatement(String),
    DuplicateLabel(String),
    UnknownLabel(String),
    InactiveHypothesis(String),
    IncompleteProof,
    StackUnderflow {
        needed: usize,
        actual: usize,
    },
    TypeMismatch {
        expected: String,
        found: String,
    },
    HypothesisMismatch {
        expected: Expression,
        found: Expression,
    },
    DisjointViolation {
        left: String,
        right: String,
    },
    FinalStackSize(usize),
    ConclusionMismatch {
        expected: Expression,
        found: Expression,
    },
    CompressedProof(String),
    Scope(String),
    InProof {
        label: String,
        source: Box<Error>,
    },
    /// A proof-artifact manifest is malformed. Manifests sit outside the
    /// logical trust base: they name artifacts and claims, but the kernel
    /// still verifies the referenced artifact itself.
    Manifest(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => write!(f, "parse error: {message}"),
            Self::InvalidSymbol(symbol) => write!(f, "invalid math symbol `{symbol}`"),
            Self::InvalidLabel(label) => write!(f, "invalid or duplicate use of label `{label}`"),
            Self::InvalidStatement(message) => write!(f, "invalid statement: {message}"),
            Self::DuplicateLabel(label) => write!(f, "label `{label}` is already defined"),
            Self::UnknownLabel(label) => write!(f, "unknown proof label `{label}`"),
            Self::InactiveHypothesis(label) => {
                write!(f, "hypothesis `{label}` is not active in this scope")
            }
            Self::IncompleteProof => write!(f, "incomplete proof step `?` is not accepted"),
            Self::StackUnderflow { needed, actual } => write!(
                f,
                "proof stack underflow: step needs {needed} entries but only {actual} are present"
            ),
            Self::TypeMismatch { expected, found } => write!(
                f,
                "proof stack type mismatch: expected typecode `{expected}`, found `{found}`"
            ),
            Self::HypothesisMismatch { expected, found } => write!(
                f,
                "proof stack entry `{}` does not match essential hypothesis `{}`",
                show_expr(found),
                show_expr(expected)
            ),
            Self::DisjointViolation { left, right } => write!(
                f,
                "distinct variable violation: `{left}` and `{right}` are not disjoint"
            ),
            Self::FinalStackSize(size) => write!(
                f,
                "proof ended with {size} stack entries instead of exactly one"
            ),
            Self::ConclusionMismatch { expected, found } => write!(
                f,
                "proved `{}` instead of the stated conclusion `{}`",
                show_expr(found),
                show_expr(expected)
            ),
            Self::CompressedProof(message) => write!(f, "compressed proof error: {message}"),
            Self::Scope(message) => write!(f, "scope error: {message}"),
            Self::InProof { label, source } => write!(f, "in proof of `{label}`: {source}"),
            Self::Manifest(message) => write!(f, "proof manifest error: {message}"),
        }
    }
}

impl std::error::Error for Error {}

fn show_expr(expr: &[String]) -> String {
    expr.join(" ")
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug)]
enum Hypothesis {
    Floating { typecode: String, variable: String },
    Essential { expression: Expression },
}

#[derive(Clone, Debug)]
struct Assertion {
    dvs: BTreeSet<(String, String)>,
    /// Mandatory hypotheses in database order, floating and essential
    /// interleaved exactly as Metamath proof application expects them.
    hypotheses: Vec<Hypothesis>,
    conclusion: Expression,
}

#[derive(Clone, Debug)]
enum Statement {
    Floating { typecode: String, variable: String },
    Essential { expression: Expression },
    Axiom(Assertion),
    Theorem(Assertion),
}

/// One accepted construction step, kept so a generated database can be
/// rendered back into the textual artifact a reader verifies.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RenderEvent {
    Constant(String),
    Variable(String),
    BeginScope,
    EndScope,
    Floating {
        label: String,
        typecode: String,
        variable: String,
    },
    Essential {
        label: String,
        expression: Expression,
    },
    Disjoint(Vec<String>),
    Axiom {
        label: String,
        conclusion: Expression,
    },
    Theorem {
        label: String,
        conclusion: Expression,
        proof: Proof,
    },
}

#[derive(Clone, Debug, Default)]
struct Frame {
    variables: HashSet<String>,
    disjoint: BTreeSet<(String, String)>,
    /// Hypothesis declaration order inside this frame. The separate vectors
    /// below index the same facts by kind; proof application needs the
    /// interleaved database order.
    hypotheses: Vec<Hypothesis>,
    floating_labels: HashMap<String, String>,
    essential_labels: HashMap<Expression, String>,
}

/// A verified Metamath database.
///
/// The mutation methods are also the programmatic generation API. Every theorem
/// is checked before it is registered, so a caller cannot use this API to place
/// an unverified theorem in the database. Axioms are different: they are part
/// of the logical trust base their database author chooses.
#[derive(Clone, Debug)]
pub struct Database {
    constants: HashSet<String>,
    frames: Vec<Frame>,
    labels: HashMap<String, Statement>,
    history: Vec<RenderEvent>,
}

impl Default for Database {
    fn default() -> Self {
        Self::new()
    }
}

impl Database {
    /// Creates an empty database with one root scope.
    pub fn new() -> Self {
        Self {
            constants: HashSet::new(),
            frames: vec![Frame::default()],
            labels: HashMap::new(),
            history: Vec::new(),
        }
    }

    /// Parses and verifies a `.mm` database.
    ///
    /// The supported subset covers constants, variables, disjointness,
    /// floating and essential hypotheses, axioms, theorems, nested scopes,
    /// comments, and normal or compressed proofs. File inclusion and `?` proof
    /// holes are deliberately rejected.
    pub fn parse(source: &str) -> Result<Self> {
        let tokens = tokenize(source)?;
        let mut database = Self::new();
        let mut position = 0;
        parse_scope(&mut database, &tokens, &mut position, true)?;
        Ok(database)
    }

    /// Returns the conclusion of a verified theorem.
    pub fn theorem(&self, label: &str) -> Option<&[String]> {
        match self.labels.get(label) {
            Some(Statement::Theorem(assertion)) => Some(&assertion.conclusion),
            _ => None,
        }
    }

    /// Returns the conclusion of an axiom.
    pub fn axiom(&self, label: &str) -> Option<&[String]> {
        match self.labels.get(label) {
            Some(Statement::Axiom(assertion)) => Some(&assertion.conclusion),
            _ => None,
        }
    }

    /// Returns the number of labelled statements in the database.
    pub fn statement_count(&self) -> usize {
        self.labels.len()
    }

    /// Renders the database as canonical `.mm` text.
    ///
    /// The renderer is intentionally structural rather than cosmetic: comments
    /// and original spacing are not preserved, but every accepted declaration,
    /// scope boundary, hypothesis, axiom, theorem and proof is emitted in the
    /// order it entered the verified database. Parsing the output therefore
    /// re-checks the same logical content. This is the bridge from a
    /// programmatic proof generator to an artifact an independent reader can
    /// verify.
    pub fn to_mm(&self) -> String {
        fn line(out: &mut String, depth: usize, text: String) {
            out.push_str(&"  ".repeat(depth));
            out.push_str(&text);
            out.push('\n');
        }

        let mut out = String::new();
        let mut depth = 0usize;
        for event in &self.history {
            match event {
                RenderEvent::Constant(symbol) => line(&mut out, depth, format!("$c {symbol} $.")),
                RenderEvent::Variable(symbol) => line(&mut out, depth, format!("$v {symbol} $.")),
                RenderEvent::BeginScope => {
                    line(&mut out, depth, "${".to_owned());
                    depth += 1;
                }
                RenderEvent::EndScope => {
                    depth = depth.saturating_sub(1);
                    line(&mut out, depth, "$}".to_owned());
                }
                RenderEvent::Floating {
                    label,
                    typecode,
                    variable,
                } => line(&mut out, depth, format!("{label} $f {typecode} {variable} $.")),
                RenderEvent::Essential { label, expression } => {
                    line(&mut out, depth, format!("{label} $e {} $.", expression.join(" ")))
                }
                RenderEvent::Disjoint(variables) => {
                    line(&mut out, depth, format!("$d {} $.", variables.join(" ")))
                }
                RenderEvent::Axiom { label, conclusion } => {
                    line(&mut out, depth, format!("{label} $a {} $.", conclusion.join(" ")))
                }
                RenderEvent::Theorem {
                    label,
                    conclusion,
                    proof,
                } => {
                    let proof_text = match proof {
                        Proof::Normal(steps) => steps.join(" "),
                        Proof::Compressed { labels, script } => {
                            format!("( {} ) {script}", labels.join(" "))
                        }
                    };
                    line(
                        &mut out,
                        depth,
                        format!("{label} $p {} $= {proof_text} $.", conclusion.join(" ")),
                    );
                }
            }
        }
        out
    }

    /// Declares a constant. Constants are global, as in Metamath.
    pub fn add_constant(&mut self, symbol: &str) -> Result<()> {
        validate_math_symbol(symbol)?;
        if self.constants.contains(symbol) {
            return Err(Error::InvalidStatement(format!(
                "constant `{symbol}` is already declared"
            )));
        }
        if self.is_active_variable(symbol) {
            return Err(Error::InvalidStatement(format!(
                "constant `{symbol}` conflicts with an active variable"
            )));
        }
        self.constants.insert(symbol.to_owned());
        self.history.push(RenderEvent::Constant(symbol.to_owned()));
        Ok(())
    }

    /// Declares a variable in the current scope.
    pub fn add_variable(&mut self, symbol: &str) -> Result<()> {
        validate_math_symbol(symbol)?;
        if self.constants.contains(symbol) {
            return Err(Error::InvalidStatement(format!(
                "variable `{symbol}` conflicts with a constant"
            )));
        }
        if self.is_active_variable(symbol) {
            return Err(Error::InvalidStatement(format!(
                "variable `{symbol}` is already active"
            )));
        }
        self.current_frame_mut()?
            .variables
            .insert(symbol.to_owned());
        self.history.push(RenderEvent::Variable(symbol.to_owned()));
        Ok(())
    }

    /// Opens a nested scope.
    pub fn begin_scope(&mut self) {
        self.frames.push(Frame::default());
        self.history.push(RenderEvent::BeginScope);
    }

    /// Closes the current nested scope.
    pub fn end_scope(&mut self) -> Result<()> {
        if self.frames.len() == 1 {
            return Err(Error::Scope("cannot close the root scope".to_owned()));
        }
        self.frames.pop();
        self.history.push(RenderEvent::EndScope);
        Ok(())
    }

    /// Declares a floating hypothesis: `variable` has type `typecode`.
    pub fn add_floating(&mut self, label: &str, typecode: &str, variable: &str) -> Result<()> {
        self.check_new_label(label)?;
        validate_math_symbol(typecode)?;
        validate_math_symbol(variable)?;
        if !self.constants.contains(typecode) {
            return Err(Error::InvalidStatement(format!(
                "typecode `{typecode}` in `{label}` is not a declared constant"
            )));
        }
        if !self.is_active_variable(variable) {
            return Err(Error::InvalidStatement(format!(
                "variable `{variable}` in `{label}` is not active"
            )));
        }
        if self
            .frames
            .iter()
            .any(|frame| frame.floating_labels.contains_key(variable))
        {
            return Err(Error::InvalidStatement(format!(
                "variable `{variable}` already has an active floating hypothesis"
            )));
        }
        let frame = self.current_frame_mut()?;
        frame.hypotheses.push(Hypothesis::Floating {
            typecode: typecode.to_owned(),
            variable: variable.to_owned(),
        });
        frame
            .floating_labels
            .insert(variable.to_owned(), label.to_owned());
        self.labels.insert(
            label.to_owned(),
            Statement::Floating {
                typecode: typecode.to_owned(),
                variable: variable.to_owned(),
            },
        );
        self.history.push(RenderEvent::Floating {
            label: label.to_owned(),
            typecode: typecode.to_owned(),
            variable: variable.to_owned(),
        });
        Ok(())
    }

    /// Declares an essential hypothesis in the current scope.
    pub fn add_essential<S>(&mut self, label: &str, expression: &[S]) -> Result<()>
    where
        S: AsRef<str>,
    {
        self.check_new_label(label)?;
        let expression = owned_expression(expression);
        self.validate_expression(&expression)?;
        let frame = self.current_frame_mut()?;
        frame.hypotheses.push(Hypothesis::Essential {
            expression: expression.clone(),
        });
        frame
            .essential_labels
            .entry(expression.clone())
            .or_insert_with(|| label.to_owned());
        self.labels
            .insert(label.to_owned(), Statement::Essential { expression: expression.clone() });
        self.history.push(RenderEvent::Essential {
            label: label.to_owned(),
            expression,
        });
        Ok(())
    }

    /// Adds a pairwise distinct-variable restriction to the current scope.
    pub fn add_disjoint<S>(&mut self, variables: &[S]) -> Result<()>
    where
        S: AsRef<str>,
    {
        if variables.len() < 2 {
            return Err(Error::InvalidStatement(
                "a $d statement needs at least two variables".to_owned(),
            ));
        }
        let mut owned = Vec::with_capacity(variables.len());
        for variable in variables {
            let variable = variable.as_ref();
            validate_math_symbol(variable)?;
            if !self.is_active_variable(variable) {
                return Err(Error::InvalidStatement(format!(
                    "`{variable}` in a $d statement is not an active variable"
                )));
            }
            owned.push(variable.to_owned());
        }
        let frame = self.current_frame_mut()?;
        for (index, left) in owned.iter().enumerate() {
            for right in owned.iter().skip(index + 1) {
                frame.disjoint.insert(normal_pair(left, right));
            }
        }
        self.history.push(RenderEvent::Disjoint(owned));
        Ok(())
    }

    /// Declares an axiom. The axiom's active hypotheses are captured now.
    pub fn add_axiom<S>(&mut self, label: &str, conclusion: &[S]) -> Result<()>
    where
        S: AsRef<str>,
    {
        self.check_new_label(label)?;
        let conclusion = owned_expression(conclusion);
        self.validate_expression(&conclusion)?;
        let assertion = self.make_assertion(conclusion.clone());
        self.labels
            .insert(label.to_owned(), Statement::Axiom(assertion));
        self.history.push(RenderEvent::Axiom {
            label: label.to_owned(),
            conclusion,
        });
        Ok(())
    }

    /// Verifies and declares a theorem.
    pub fn add_theorem<S>(&mut self, label: &str, conclusion: &[S], proof: Proof) -> Result<()>
    where
        S: AsRef<str>,
    {
        self.check_new_label(label)?;
        let conclusion = owned_expression(conclusion);
        self.validate_expression(&conclusion)?;
        let assertion = self.make_assertion(conclusion.clone());
        self.verify_proof(&assertion, &proof)
            .map_err(|error| Error::InProof {
                label: label.to_owned(),
                source: Box::new(error),
            })?;
        self.labels
            .insert(label.to_owned(), Statement::Theorem(assertion));
        self.history.push(RenderEvent::Theorem {
            label: label.to_owned(),
            conclusion,
            proof,
        });
        Ok(())
    }

    fn current_frame_mut(&mut self) -> Result<&mut Frame> {
        self.frames
            .last_mut()
            .ok_or_else(|| Error::Scope("database has no scope".to_owned()))
    }

    fn check_new_label(&self, label: &str) -> Result<()> {
        validate_label(label)?;
        if self.labels.contains_key(label) {
            return Err(Error::DuplicateLabel(label.to_owned()));
        }
        Ok(())
    }

    fn validate_expression(&self, expression: &[String]) -> Result<()> {
        if expression.len() < 2 {
            return Err(Error::InvalidStatement(
                "an expression needs a typecode and at least one math token".to_owned(),
            ));
        }
        if !self.constants.contains(&expression[0]) {
            return Err(Error::InvalidStatement(format!(
                "typecode `{}` is not a declared constant",
                expression[0]
            )));
        }
        for token in expression {
            validate_math_symbol(token)?;
            let is_variable = self.is_active_variable(token);
            if !self.constants.contains(token) && !is_variable {
                return Err(Error::InvalidStatement(format!(
                    "token `{token}` is not an active constant or variable"
                )));
            }
            if is_variable && self.lookup_floating_label(token).is_none() {
                return Err(Error::InvalidStatement(format!(
                    "variable `{token}` has no active floating hypothesis"
                )));
            }
        }
        Ok(())
    }

    fn make_assertion(&self, conclusion: Expression) -> Assertion {
        let mut essential_expressions = Vec::new();
        for frame in &self.frames {
            for hypothesis in &frame.hypotheses {
                if let Hypothesis::Essential { expression } = hypothesis {
                    essential_expressions.push(expression);
                }
            }
        }

        let mut mandatory_vars = BTreeSet::new();
        for expression in essential_expressions.iter().chain(std::iter::once(&&conclusion)) {
            for token in expression.iter() {
                if self.is_active_variable(token) {
                    mandatory_vars.insert(token.clone());
                }
            }
        }

        let mut dvs = BTreeSet::new();
        for frame in &self.frames {
            for pair in &frame.disjoint {
                if mandatory_vars.contains(&pair.0) && mandatory_vars.contains(&pair.1) {
                    dvs.insert(pair.clone());
                }
            }
        }

        let mut hypotheses = Vec::new();
        for frame in &self.frames {
            for hypothesis in &frame.hypotheses {
                match hypothesis {
                    Hypothesis::Floating { variable, .. } if mandatory_vars.contains(variable) => {
                        hypotheses.push(hypothesis.clone());
                    }
                    Hypothesis::Essential { .. } => hypotheses.push(hypothesis.clone()),
                    Hypothesis::Floating { .. } => {}
                }
            }
        }

        Assertion {
            dvs,
            hypotheses,
            conclusion,
        }
    }

    fn verify_proof(&self, assertion: &Assertion, proof: &Proof) -> Result<()> {
        let mut stack = Vec::new();
        match proof {
            Proof::Normal(steps) => self.verify_normal(steps, &mut stack)?,
            Proof::Compressed { labels, script } => {
                self.verify_compressed(assertion, labels, script, &mut stack)?
            }
        }
        if stack.len() != 1 {
            return Err(Error::FinalStackSize(stack.len()));
        }
        if stack[0] != assertion.conclusion {
            return Err(Error::ConclusionMismatch {
                expected: assertion.conclusion.clone(),
                found: stack[0].clone(),
            });
        }
        Ok(())
    }

    fn verify_normal(&self, steps: &[String], stack: &mut Vec<Expression>) -> Result<()> {
        for label in steps {
            if label == "?" {
                return Err(Error::IncompleteProof);
            }
            let statement = self
                .labels
                .get(label)
                .ok_or_else(|| Error::UnknownLabel(label.clone()))?;
            if matches!(
                statement,
                Statement::Floating { .. } | Statement::Essential { .. }
            ) && !self.is_active_hypothesis_label(label)
            {
                return Err(Error::InactiveHypothesis(label.clone()));
            }
            self.treat_step(statement, stack)?;
        }
        Ok(())
    }

    fn verify_compressed(
        &self,
        assertion: &Assertion,
        labels: &[String],
        script: &str,
        stack: &mut Vec<Expression>,
    ) -> Result<()> {
        let mut proof_labels = Vec::new();
        for hypothesis in &assertion.hypotheses {
            let label = match hypothesis {
                Hypothesis::Floating { variable, .. } => self.lookup_floating_label(variable).ok_or_else(|| {
                    Error::CompressedProof(format!(
                        "no active floating hypothesis label for variable `{variable}`"
                    ))
                })?,
                Hypothesis::Essential { expression } => self.lookup_essential_label(expression).ok_or_else(|| {
                    Error::CompressedProof(
                        "no active essential hypothesis label for a mandatory hypothesis".to_owned(),
                    )
                })?,
            };
            proof_labels.push(label);
        }
        let mandatory: HashSet<&str> = proof_labels.iter().map(String::as_str).collect();
        for label in labels {
            if mandatory.contains(label.as_str()) {
                return Err(Error::CompressedProof(format!(
                    "label `{label}` duplicates a mandatory hypothesis"
                )));
            }
            let statement = self
                .labels
                .get(label)
                .ok_or_else(|| Error::UnknownLabel(label.clone()))?;
            if matches!(
                statement,
                Statement::Floating { .. } | Statement::Essential { .. }
            ) && !self.is_active_hypothesis_label(label)
            {
                return Err(Error::InactiveHypothesis(label.clone()));
            }
        }
        proof_labels.extend(labels.iter().cloned());

        let codes = decode_compressed_script(script)?;
        let label_count = proof_labels.len();
        let mut saved = Vec::new();
        for code in codes {
            if code == -1 {
                let statement = stack.last().cloned().ok_or_else(|| {
                    Error::CompressedProof("`Z` saves a statement from an empty stack".to_owned())
                })?;
                saved.push(statement);
            } else if code < 0 {
                return Err(Error::CompressedProof(format!(
                    "invalid negative proof reference {code}"
                )));
            } else {
                let index = code as usize;
                if index < label_count {
                    let label = &proof_labels[index];
                    let statement = self
                        .labels
                        .get(label)
                        .ok_or_else(|| Error::UnknownLabel(label.clone()))?;
                    if matches!(
                        statement,
                        Statement::Floating { .. } | Statement::Essential { .. }
                    ) && !self.is_active_hypothesis_label(label)
                    {
                        return Err(Error::InactiveHypothesis(label.clone()));
                    }
                    self.treat_step(statement, stack)?;
                } else if index < label_count + saved.len() {
                    stack.push(saved[index - label_count].clone());
                } else {
                    return Err(Error::CompressedProof(format!(
                        "proof reference {index} has only {label_count} labels and {} saved steps",
                        saved.len()
                    )));
                }
            }
        }
        Ok(())
    }

    fn treat_step(&self, statement: &Statement, stack: &mut Vec<Expression>) -> Result<()> {
        match statement {
            Statement::Floating { typecode, variable } => {
                stack.push(vec![typecode.clone(), variable.clone()])
            }
            Statement::Essential { expression } => stack.push(expression.clone()),
            Statement::Axiom(assertion) | Statement::Theorem(assertion) => {
                self.apply_assertion(assertion, stack)?
            }
        }
        Ok(())
    }

    fn apply_assertion(&self, assertion: &Assertion, stack: &mut Vec<Expression>) -> Result<()> {
        let hypothesis_count = assertion.hypotheses.len();
        if stack.len() < hypothesis_count {
            return Err(Error::StackUnderflow {
                needed: hypothesis_count,
                actual: stack.len(),
            });
        }

        let mut substitution: HashMap<String, Expression> = HashMap::new();
        for (position, hypothesis) in (stack.len() - hypothesis_count..).zip(&assertion.hypotheses) {
            match hypothesis {
                Hypothesis::Floating { typecode, variable } => {
                    let entry = &stack[position];
                    if entry.first().map(String::as_str) != Some(typecode.as_str()) {
                        return Err(Error::TypeMismatch {
                            expected: typecode.clone(),
                            found: entry.first().cloned().unwrap_or_default(),
                        });
                    }
                    substitution.insert(variable.clone(), entry[1..].to_vec());
                }
                Hypothesis::Essential { expression } => {
                    let expected = apply_substitution(expression, &substitution);
                    if stack[position] != expected {
                        return Err(Error::HypothesisMismatch {
                            expected,
                            found: stack[position].clone(),
                        });
                    }
                }
            }
        }

        for (left, right) in &assertion.dvs {
            let left_expr = substitution.get(left).ok_or_else(|| {
                Error::InvalidStatement(format!("distinct variable `{left}` has no substitution"))
            })?;
            let right_expr = substitution.get(right).ok_or_else(|| {
                Error::InvalidStatement(format!("distinct variable `{right}` has no substitution"))
            })?;
            let left_vars = self.variables_in(left_expr);
            let right_vars = self.variables_in(right_expr);
            for left_var in &left_vars {
                for right_var in &right_vars {
                    if left_var == right_var || !self.lookup_disjoint(left_var, right_var) {
                        return Err(Error::DisjointViolation {
                            left: left_var.clone(),
                            right: right_var.clone(),
                        });
                    }
                }
            }
        }

        let new_len = stack.len() - hypothesis_count;
        stack.truncate(new_len);
        stack.push(apply_substitution(&assertion.conclusion, &substitution));
        Ok(())
    }

    fn is_active_variable(&self, token: &str) -> bool {
        self.frames
            .iter()
            .any(|frame| frame.variables.contains(token))
    }

    fn lookup_disjoint(&self, left: &str, right: &str) -> bool {
        let pair = normal_pair(left, right);
        self.frames
            .iter()
            .any(|frame| frame.disjoint.contains(&pair))
    }

    fn lookup_floating_label(&self, variable: &str) -> Option<String> {
        self.frames
            .iter()
            .find_map(|frame| frame.floating_labels.get(variable).cloned())
    }

    fn lookup_essential_label(&self, expression: &[String]) -> Option<String> {
        self.frames
            .iter()
            .find_map(|frame| frame.essential_labels.get(expression).cloned())
    }

    fn is_active_hypothesis_label(&self, label: &str) -> bool {
        self.frames.iter().any(|frame| {
            frame.floating_labels.values().any(|item| item == label)
                || frame.essential_labels.values().any(|item| item == label)
        })
    }

    fn variables_in(&self, expression: &[String]) -> BTreeSet<String> {
        expression
            .iter()
            .filter(|token| self.is_active_variable(token))
            .cloned()
            .collect()
    }
}

fn apply_substitution(
    expression: &[String],
    substitution: &HashMap<String, Expression>,
) -> Expression {
    let mut result = Vec::new();
    for token in expression {
        if let Some(replacement) = substitution.get(token) {
            result.extend(replacement.iter().cloned());
        } else {
            result.push(token.clone());
        }
    }
    result
}

fn decode_compressed_script(script: &str) -> Result<Vec<isize>> {
    if script.is_empty() {
        return Err(Error::CompressedProof("empty proof script".to_owned()));
    }
    let mut result = Vec::new();
    let mut current = 0isize;
    for character in script.chars() {
        match character {
            'Z' => {
                if current != 0 {
                    return Err(Error::CompressedProof(
                        "`Z` cannot continue a multi-digit reference".to_owned(),
                    ));
                }
                result.push(-1);
            }
            'A'..='T' => {
                result.push(20 * current + (character as isize - 'A' as isize));
                current = 0;
            }
            'U'..='Y' => {
                current = 5 * current + (character as isize - 'U' as isize) + 1;
            }
            _ => {
                return Err(Error::CompressedProof(format!(
                    "invalid character `{character}` in proof script"
                )))
            }
        }
    }
    if current != 0 {
        return Err(Error::CompressedProof(
            "proof script ends inside a multi-digit reference".to_owned(),
        ));
    }
    Ok(result)
}

fn tokenize(source: &str) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    let mut in_comment = false;
    for token in source.split_whitespace() {
        if in_comment {
            if token == "$)" {
                in_comment = false;
            } else if token.contains("$(") || token.contains("$)") {
                return Err(Error::Parse(
                    "comments cannot nest or contain `$)` inside a token".to_owned(),
                ));
            }
            continue;
        }
        if token == "$(" {
            in_comment = true;
            continue;
        }
        if token == "$)" {
            return Err(Error::Parse("unexpected `$)` outside a comment".to_owned()));
        }
        tokens.push(token.to_owned());
    }
    if in_comment {
        return Err(Error::Parse("unclosed comment at end of file".to_owned()));
    }
    Ok(tokens)
}

fn parse_scope(
    database: &mut Database,
    tokens: &[String],
    position: &mut usize,
    root: bool,
) -> Result<()> {
    let mut pending_label: Option<String> = None;
    loop {
        let Some(token) = tokens.get(*position) else {
            if root {
                if pending_label.is_some() {
                    return Err(Error::Parse("file ends after a label".to_owned()));
                }
                return Ok(());
            }
            return Err(Error::Scope(
                "unclosed `${` block at end of file".to_owned(),
            ));
        };
        *position += 1;
        match token.as_str() {
            "$c" => {
                reject_pending(&pending_label, "$c")?;
                for symbol in read_until(tokens, position, "$.")? {
                    database.add_constant(&symbol)?;
                }
            }
            "$v" => {
                reject_pending(&pending_label, "$v")?;
                for symbol in read_until(tokens, position, "$.")? {
                    database.add_variable(&symbol)?;
                }
            }
            "$d" => {
                reject_pending(&pending_label, "$d")?;
                let variables = read_until(tokens, position, "$.")?;
                database.add_disjoint(&variables)?;
            }
            "$f" => {
                let label = take_pending_label(&mut pending_label, "$f")?;
                let statement = read_until(tokens, position, "$.")?;
                if statement.len() != 2 {
                    return Err(Error::InvalidStatement(
                        "a $f statement needs exactly a typecode and a variable".to_owned(),
                    ));
                }
                database.add_floating(&label, &statement[0], &statement[1])?;
            }
            "$e" => {
                let label = take_pending_label(&mut pending_label, "$e")?;
                let expression = read_until(tokens, position, "$.")?;
                database.add_essential(&label, &expression)?;
            }
            "$a" => {
                let label = take_pending_label(&mut pending_label, "$a")?;
                let expression = read_until(tokens, position, "$.")?;
                database.add_axiom(&label, &expression)?;
            }
            "$p" => {
                let label = take_pending_label(&mut pending_label, "$p")?;
                let conclusion = read_until(tokens, position, "$=")?;
                let proof_tokens = read_until(tokens, position, "$.")?;
                let proof = proof_from_tokens(&proof_tokens)?;
                database.add_theorem(&label, &conclusion, proof)?;
            }
            "${" => {
                reject_pending(&pending_label, "${")?;
                database.begin_scope();
                parse_scope(database, tokens, position, false)?;
            }
            "$}" => {
                if root {
                    return Err(Error::Scope("`$}` without a matching `${`".to_owned()));
                }
                reject_pending(&pending_label, "$}")?;
                database.end_scope()?;
                return Ok(());
            }
            "$[" | "$]" => {
                return Err(Error::Parse(
                    "file inclusion is outside this kernel's subset".to_owned(),
                ));
            }
            unknown if unknown.starts_with('$') => {
                return Err(Error::Parse(format!("unknown token `{unknown}`")));
            }
            label => {
                if pending_label.is_some() {
                    return Err(Error::Parse(
                        "a label must be followed by $f, $e, $a, or $p".to_owned(),
                    ));
                }
                validate_label(label)?;
                if database.labels.contains_key(label) {
                    return Err(Error::DuplicateLabel(label.to_owned()));
                }
                pending_label = Some(label.to_owned());
            }
        }
    }
}

fn reject_pending(pending_label: &Option<String>, construct: &str) -> Result<()> {
    if pending_label.is_some() {
        return Err(Error::Parse(format!(
            "a label cannot be attached to {construct}"
        )));
    }
    Ok(())
}

fn take_pending_label(pending_label: &mut Option<String>, construct: &str) -> Result<String> {
    pending_label
        .take()
        .ok_or_else(|| Error::Parse(format!("{construct} statement needs a preceding label")))
}

fn read_until(tokens: &[String], position: &mut usize, end: &str) -> Result<Vec<String>> {
    let start = *position;
    while *position < tokens.len() && tokens[*position] != end {
        *position += 1;
    }
    if *position == tokens.len() {
        return Err(Error::Parse(format!("statement is missing `{end}`")));
    }
    let result = tokens[start..*position].to_vec();
    *position += 1;
    Ok(result)
}

fn proof_from_tokens(tokens: &[String]) -> Result<Proof> {
    if tokens.is_empty() {
        return Err(Error::Parse("a $p proof cannot be empty".to_owned()));
    }
    if tokens[0] != "(" {
        return Ok(Proof::Normal(tokens.to_vec()));
    }
    let close = tokens
        .iter()
        .position(|token| token == ")")
        .ok_or_else(|| Error::Parse("compressed proof is missing `)`".to_owned()))?;
    if close == 0 {
        return Err(Error::Parse(
            "compressed proof label block is malformed".to_owned(),
        ));
    }
    let labels = tokens[1..close].to_vec();
    let script = tokens[close + 1..].concat();
    if script.is_empty() {
        return Err(Error::CompressedProof(
            "compressed proof has no script".to_owned(),
        ));
    }
    Ok(Proof::Compressed { labels, script })
}

fn validate_math_symbol(symbol: &str) -> Result<()> {
    if symbol.is_empty() || symbol.contains('$') || symbol.chars().any(char::is_whitespace) {
        return Err(Error::InvalidSymbol(symbol.to_owned()));
    }
    Ok(())
}

fn validate_label(label: &str) -> Result<()> {
    if label.is_empty()
        || !label
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, '-' | '_' | '.'))
    {
        return Err(Error::InvalidLabel(label.to_owned()));
    }
    Ok(())
}

fn owned_expression<S>(expression: &[S]) -> Expression
where
    S: AsRef<str>,
{
    expression
        .iter()
        .map(|token| token.as_ref().to_owned())
        .collect()
}

fn normal_pair(left: &str, right: &str) -> (String, String) {
    if left <= right {
        (left.to_owned(), right.to_owned())
    } else {
        (right.to_owned(), left.to_owned())
    }
}

/// Allocates `len` bytes for a host embedding.
///
/// The host writes its input into the returned wasm-memory range and releases
/// it with [`nina_mm_free`]. This explicit allocation entry point keeps the
/// host out of the Rust allocator's address-space layout. It is small enough
/// to wrap by hand; pulling in a binding generator for two integer functions
/// would enlarge the trusted artifact without making the boundary clearer.
///
/// Returns null for a zero length or allocation failure.
#[no_mangle]
pub extern "C" fn nina_mm_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let boxed = vec![0_u8; len].into_boxed_slice();
    Box::into_raw(boxed) as *mut u8
}

/// Releases a range allocated by [`nina_mm_alloc`].
///
/// # Safety
///
/// `ptr` must have come from `nina_mm_alloc(len)` with the same `len`, and it
/// must not be released twice.
#[no_mangle]
pub unsafe extern "C" fn nina_mm_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let slice = std::ptr::slice_from_raw_parts_mut(ptr, len);
    drop(Box::from_raw(slice));
}

/// Verifies a database held in memory by a host embedding.
///
/// Returns 0 when the database verifies, 1 when the bytes are not UTF-8, and
/// 2 when parsing or proof verification fails. This deliberately small ABI is
/// enough for the wasm portability probe; it is not the proposed browser API.
///
/// # Safety
///
/// `ptr` must point to `len` readable bytes for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn nina_mm_verify(ptr: *const u8, len: usize) -> u32 {
    if ptr.is_null() {
        return 2;
    }
    let bytes = std::slice::from_raw_parts(ptr, len);
    let Ok(source) = std::str::from_utf8(bytes) else {
        return 1;
    };
    if Database::parse(source).is_ok() {
        0
    } else {
        2
    }
}

/// Verifies a database and requires `label` to name a theorem in it.
///
/// Returns 0 when the database verifies and the theorem exists, 1 when either
/// byte range is not UTF-8, 2 when parsing or proof verification fails, and 3
/// when the verified database has no theorem under `label`.
///
/// # Safety
///
/// Both pointer ranges must be readable for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn nina_mm_verify_theorem(
    database_ptr: *const u8,
    database_len: usize,
    label_ptr: *const u8,
    label_len: usize,
) -> u32 {
    if database_ptr.is_null() || label_ptr.is_null() {
        return 2;
    }
    let database_bytes = std::slice::from_raw_parts(database_ptr, database_len);
    let label_bytes = std::slice::from_raw_parts(label_ptr, label_len);
    let (Ok(source), Ok(label)) = (
        std::str::from_utf8(database_bytes),
        std::str::from_utf8(label_bytes),
    ) else {
        return 1;
    };
    let Ok(database) = Database::parse(source) else {
        return 2;
    };
    if database.theorem(label).is_some() { 0 } else { 3 }
}

/// Returns the kernel version.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn propositional_database(proof: &str) -> String {
        format!(
            r#"
$( Intuitionistic propositional logic, after the standard Metamath example. $)
$c |- wff ( ) -> $.
$v ph ps ch $.
wph $f wff ph $.
wps $f wff ps $.
wch $f wff ch $.
wi $a wff ( ph -> ps ) $.
ax-1 $a |- ( ph -> ( ps -> ph ) ) $.
ax-2 $a |- ( ( ph -> ( ps -> ch ) ) -> ( ( ph -> ps ) -> ( ph -> ch ) ) ) $.
${{
  maj $e |- ( ph -> ps ) $.
  min $e |- ph $.
  ax-mp $a |- ps $.
$}}
id1 $p |- ( ph -> ph ) $=
  {proof} $.
"#
        )
    }

    const ID1_NORMAL: &str = "\
wph wph wph wi wi wph wph wi wph wph wph wi wph wi wi \
wph wph wph wi wi wph wph wi wi wph wph wph wi wph ax-2 \
wph wph wph wi ax-1 ax-mp wph wph ax-1 ax-mp";

    const ID1_COMPRESSED: &str = "( wi ax-2 ax-1 ax-mp ) AAABZBZFAFABBGFBAFACAFDEAADE";

    #[test]
    fn verifies_identity_proof_end_to_end() {
        let database = Database::parse(&propositional_database(ID1_NORMAL)).unwrap();
        assert_eq!(
            database.theorem("id1").unwrap(),
            &["|-", "(", "ph", "->", "ph", ")"]
        );
    }

    #[test]
    fn verifies_compressed_identity_proof() {
        let database = Database::parse(&propositional_database(ID1_COMPRESSED)).unwrap();
        assert!(database.theorem("id1").is_some());
    }

    fn modus_ponens_database(steps: &str, theorem_label: &str) -> String {
        format!(
            r#"
$c |- wff ( ) -> $.
$v ph ps ch $.
wph $f wff ph $.
wps $f wff ps $.
wch $f wff ch $.
wi $a wff ( ph -> ps ) $.
${{
  min $e |- ph $.
  maj $e |- ( ph -> ps ) $.
  ax-mp $a |- ps $.
$}}
${{
  hp $e |- ph $.
  hpq $e |- ( ph -> ps ) $.
  {theorem_label} $p |- ps $= {steps} $.
$}}
"#
        )
    }

    #[test]
    fn verifies_a_theorem_with_essential_hypotheses() {
        let source = modus_ponens_database("wph wps hp hpq ax-mp", "use-mp");
        let database = Database::parse(&source).unwrap();
        assert_eq!(database.theorem("use-mp").unwrap(), &["|-", "ps"]);
    }

    #[test]
    fn rejects_swapped_hypotheses() {
        let source = modus_ponens_database("wph wps hpq hp ax-mp", "bad-mp");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::HypothesisMismatch { .. }));
    }

    #[test]
    fn rejects_a_bad_substitution_type() {
        let source = modus_ponens_database("hp wps hp hpq ax-mp", "bad-type");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::TypeMismatch { .. }));
    }

    #[test]
    fn rejects_stack_underflow() {
        let source = modus_ponens_database("ax-mp", "underflow");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(
            error,
            Error::StackUnderflow {
                needed: 4,
                actual: 0
            }
        ));
    }

    #[test]
    fn rejects_extra_stack_entries() {
        let source = modus_ponens_database("wph wps hp hpq ax-mp wph", "extra");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::FinalStackSize(2)));
    }

    #[test]
    fn rejects_a_proof_of_a_different_conclusion() {
        let source = modus_ponens_database("wph wps hp hpq ax-mp", "use-mp")
            .replace("use-mp $p |- ps", "use-mp $p |- ph");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::ConclusionMismatch { .. }));
    }

    #[test]
    fn rejects_an_inactive_scoped_hypothesis() {
        let source = r#"
$c |- wff $.
$v ph $.
wph $f wff ph $.
${
  hp $e |- ph $.
$}
use-after-scope $p |- ph $= hp $.
"#;
        let error = Database::parse(source).unwrap_err();
        assert!(matches!(
            error,
            Error::InactiveHypothesis(label) if label == "hp"
        ));
    }

    #[test]
    fn rejects_a_cyclic_or_forward_reference() {
        let source = propositional_database("id1");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::UnknownLabel(label) if label == "id1"));
    }

    fn distinct_database(theorem: &str, proof: &str) -> String {
        format!(
            r#"
$c set prop $.
$v x y $.
vx $f set x $.
vy $f set y $.
${{
  $d x y $.
  ax-dist $a prop x y $.
  {theorem} $p {proof} $.
$}}
"#
        )
    }

    #[test]
    fn accepts_a_substitution_that_preserves_distinctness() {
        let source = distinct_database("ok-dist", "prop x y $= vx vy ax-dist");
        let database = Database::parse(&source).unwrap();
        assert_eq!(database.theorem("ok-dist").unwrap(), &["prop", "x", "y"]);
    }

    #[test]
    fn rejects_a_substitution_that_merges_distinct_variables() {
        let source = distinct_database("bad-dist", "prop y y $= vy vy ax-dist");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::DisjointViolation { .. }));
    }

    #[test]
    fn rejects_distinct_variables_without_an_active_restriction() {
        let source = r#"
$c set prop $.
$v x y $.
vx $f set x $.
vy $f set y $.
${
  $d x y $.
  ax-dist $a prop x y $.
$}
outside-scope $p prop x y $= vx vy ax-dist $.
"#;
        let error = Database::parse(source).unwrap_err();
        assert!(matches!(error, Error::DisjointViolation { .. }));
    }

    #[test]
    fn programmatic_api_verifies_generated_theorems() {
        let mut database = Database::new();
        database.add_constant("|-").unwrap();
        database.add_constant("wff").unwrap();
        database.add_constant("(").unwrap();
        database.add_constant(")").unwrap();
        database.add_constant("->").unwrap();
        database.add_variable("ph").unwrap();
        database.add_variable("ps").unwrap();
        database.add_floating("wph", "wff", "ph").unwrap();
        database.add_floating("wps", "wff", "ps").unwrap();
        database
            .add_axiom("wi", &["wff", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database.begin_scope();
        database.add_essential("min", &["|-", "ph"]).unwrap();
        database
            .add_essential("maj", &["|-", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database.add_axiom("ax-mp", &["|-", "ps"]).unwrap();
        database.end_scope().unwrap();
        database.begin_scope();
        database.add_essential("hp", &["|-", "ph"]).unwrap();
        database
            .add_essential("hpq", &["|-", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database
            .add_theorem(
                "generated-mp",
                &["|-", "ps"],
                Proof::normal(["wph", "wps", "hp", "hpq", "ax-mp"]),
            )
            .unwrap();
        database.end_scope().unwrap();
        assert_eq!(database.theorem("generated-mp").unwrap(), &["|-", "ps"]);
    }

    #[test]
    fn rejects_malformed_compressed_script() {
        let source = propositional_database("( wi ax-2 ax-1 ax-mp ) AAABZBZFAFABBGFBAFACAFDEAADEU");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::CompressedProof(_)));
    }

    fn interleaved_hypothesis_database(proof: &str) -> String {
        format!(
            r#"
$c |- wff $.
$v P Q $.
wp $f wff P $.
h $e |- P $.
wq $f wff Q $.
rule $a |- Q $.
thm $p |- Q $= {proof} $.
"#
        )
    }

    #[test]
    fn applies_mandatory_hypotheses_in_database_order() {
        // `wq` is mandatory because Q occurs in the conclusion, even though
        // its floating hypothesis is declared after essential hypothesis h.
        // Metamath's stack order is the interleaved database order wp,h,wq,
        // not all floating hypotheses followed by all essential hypotheses.
        let database = Database::parse(&interleaved_hypothesis_database("wp h wq rule")).unwrap();
        assert_eq!(database.theorem("thm").unwrap(), &["|-", "Q"]);

        let error = Database::parse(&interleaved_hypothesis_database("wp wq h rule")).unwrap_err();
        assert!(matches!(error, Error::HypothesisMismatch { .. }));
    }

    #[test]
    fn compressed_proofs_use_the_same_interleaved_hypothesis_order() {
        let database = Database::parse(&interleaved_hypothesis_database("( rule ) ABCD")).unwrap();
        assert_eq!(database.theorem("thm").unwrap(), &["|-", "Q"]);
    }

    #[test]
    fn compressed_label_lists_reject_mandatory_hypotheses() {
        let source = propositional_database("( wph wi ax-2 ax-1 ax-mp ) AAABZBZFAFABBGFBAFACAFDEAADE");
        let error = Database::parse(&source).unwrap_err();
        assert!(matches!(error, Error::CompressedProof(_)));
    }

    #[test]
    fn renderer_roundtrips_a_parsed_database() {
        let source = propositional_database(ID1_COMPRESSED);
        let database = Database::parse(&source).unwrap();
        let rendered = database.to_mm();
        let reparsed = Database::parse(&rendered).unwrap();
        assert_eq!(reparsed.statement_count(), database.statement_count());
        assert_eq!(reparsed.theorem("id1"), database.theorem("id1"));
    }

    #[test]
    fn renderer_serializes_a_programmatically_generated_proof() {
        let mut database = Database::new();
        for symbol in ["|-", "wff", "(", ")", "->"] {
            database.add_constant(symbol).unwrap();
        }
        database.add_variable("ph").unwrap();
        database.add_variable("ps").unwrap();
        database.add_floating("wph", "wff", "ph").unwrap();
        database.add_floating("wps", "wff", "ps").unwrap();
        database
            .add_axiom("wi", &["wff", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database.begin_scope();
        database.add_essential("min", &["|-", "ph"]).unwrap();
        database
            .add_essential("maj", &["|-", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database.add_axiom("ax-mp", &["|-", "ps"]).unwrap();
        database.end_scope().unwrap();
        database.begin_scope();
        database.add_essential("hp", &["|-", "ph"]).unwrap();
        database
            .add_essential("hpq", &["|-", "(", "ph", "->", "ps", ")"])
            .unwrap();
        database
            .add_theorem(
                "generated-mp",
                &["|-", "ps"],
                Proof::normal(["wph", "wps", "hp", "hpq", "ax-mp"]),
            )
            .unwrap();
        database.end_scope().unwrap();

        let rendered = database.to_mm();
        let reparsed = Database::parse(&rendered).unwrap();
        assert_eq!(reparsed.theorem("generated-mp").unwrap(), &["|-", "ps"]);
    }

    #[test]
    fn manifest_roundtrips_and_checks_references() {
        let hash = "0".repeat(64);
        let manifest = ProofManifest {
            artifacts: vec![ProofArtifact {
                id: "identity-mm".to_owned(),
                format: "metamath-mm".to_owned(),
                sha256: hash,
            }],
            claims: vec![ProofClaim {
                id: "demo.identity".to_owned(),
                artifact: "identity-mm".to_owned(),
                theorem: "id1".to_owned(),
            }],
        };
        let rendered = manifest.render();
        assert_eq!(ProofManifest::parse(&rendered).unwrap(), manifest);

        let unknown = rendered.replace("identity-mm id1", "missing-mm id1");
        assert!(matches!(
            ProofManifest::parse(&unknown),
            Err(Error::Manifest(message)) if message.contains("unknown artifact")
        ));
    }

    #[test]
    fn manifest_rejects_malformed_records() {
        let valid = format!(
            "nina-proof-manifest/1\nartifact a metamath-mm sha256:{}\nclaim c a id1\n",
            "0".repeat(64)
        );
        let cases = [
            ("missing version", valid.replace("nina-proof-manifest/1\n", "")),
            ("uppercase hash", valid.replace('0', "A")),
            ("bad format", valid.replace("metamath-mm", "mm0")),
            ("extra field", valid.replace("claim c a id1", "claim c a id1 extra")),
            ("empty claim id", valid.replace("claim c", "claim ")),
        ];
        for (name, source) in cases {
            assert!(
                matches!(ProofManifest::parse(&source), Err(Error::Manifest(_))),
                "case {name} unexpectedly parsed"
            );
        }
    }

    #[test]
    fn parser_rejects_a_systematic_malformed_input_matrix() {
        let valid = propositional_database(ID1_NORMAL);
        let cases: Vec<(&str, String)> = vec![
            ("incomplete statement", "$c |-".to_owned()),
            ("unterminated comment", "$( never closed".to_owned()),
            ("unknown keyword", "$z nope $.".to_owned()),
            ("root close", "$}".to_owned()),
            ("unclosed scope", "${".to_owned()),
            (
                "duplicate constant",
                "$c |- $.\n$c |- $.".to_owned(),
            ),
            (
                "duplicate label",
                valid.replace("ax-2 $a", "ax-1 $a"),
            ),
            (
                "undeclared expression token",
                valid.replace("wff ( ph -> ps )", "wff ( ph -> ps ?missing )"),
            ),
            (
                "proof hole",
                valid.replace(ID1_NORMAL, "?"),
            ),
            (
                "unknown proof label",
                valid.replace(ID1_NORMAL, "wph missing-label"),
            ),
            (
                "compressed bad character",
                propositional_database("( wi ax-2 ax-1 ax-mp ) A!"),
            ),
            (
                "compressed empty saved step",
                propositional_database("( wi ax-2 ax-1 ax-mp ) Z"),
            ),
            (
                "compressed saved step overflow",
                propositional_database("( wi ax-2 ax-1 ax-mp ) AAAAAAAAAAAAAAAAAAAAAU"),
            ),
            (
                "unclosed proof",
                valid.replace("wph wph ax-1 ax-mp $.", "wph wph ax-1 ax-mp"),
            ),
            (
                "inactive disjoint variable",
                "$c set $.\n$v x $.\nvx $f set x $.\n$d x y $.".to_owned(),
            ),
        ];
        assert_eq!(cases.len(), 15);
        for (name, source) in cases {
            assert!(
                Database::parse(&source).is_err(),
                "case {name} unexpectedly verified:\n{source}"
            );
        }
    }

}
