//! The shape of a row of the operation table. The rows themselves are
//! generated from `tables/operations.toml` into [`crate::table`].

use exact_diag::Id;
use exact_op::Handler;

#[derive(Debug, serde::Serialize)]
pub struct Budget {
    pub verbs: usize,
    pub help_bytes: usize,
}

#[derive(Debug, serde::Serialize)]
pub struct FlagSpec {
    pub name: &'static str,
    pub help: &'static str,
}

/// A named argument that takes a value: `--name <value>` or `--name=<value>`.
#[derive(Debug)]
pub struct ArgSpec {
    pub name: &'static str,
    pub kind: ArgKind,
    pub positional: bool,
    pub required: bool,
    pub help: &'static str,
    /// An integer's inclusive bounds.
    pub range: Option<(i64, i64)>,
}

/// The names in the operation table are also the spellings in help and JSON.
macro_rules! vocabulary {
    ($name:ident { $($(#[$doc:meta])* $variant:ident => $word:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$doc])* $variant),+
        }
        impl $name {
            pub fn word(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }
        }
    };
}

vocabulary!(ArgKind {
    String => "string",
    /// A file that exists, read from the current directory.
    Path => "path",
    Integer => "integer",
});

#[derive(Debug, serde::Serialize)]
pub struct TargetSpec {
    pub name: &'static str,
    pub required: bool,
    pub help: &'static str,
}

vocabulary!(SideEffect {
    WritesFiles => "writes-files",
    Network => "network",
    Spawns => "spawns",
    Device => "device",
});

vocabulary!(Progress {
    /// One envelope, at the end.
    None => "none",
    /// Progress events before the envelope.
    Events => "events",
});

vocabulary!(Cancellation {
    /// Nothing to undo.
    Instant => "instant",
    /// Interrupted, each file it writes is wholly old or wholly new.
    /// There is no promise across files.
    PerFile => "per-file",
});

/// A row of the operation table.
#[derive(Debug)]
pub struct OpSpec {
    pub verb: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub handler: Handler,
    /// The hosts it can be aimed at. Unless `engine`, empty means it takes no host and
    /// otherwise it needs one of these.
    pub hosts: &'static [&'static str],
    /// The host is optional: with none, the verb acts on the session's own engine.
    pub engine: bool,
    /// For a non-engine verb with an optional host, what the verb does when the host is omitted.
    pub without_host: Option<&'static str>,
    pub target: Option<TargetSpec>,
    pub flags: &'static [FlagSpec],
    pub args: &'static [ArgSpec],
    pub side_effects: &'static [SideEffect],
    pub progress: Progress,
    pub cancellation: Cancellation,
    /// The ids its handler emits, beyond the parser's.
    pub refusals: &'static [Id],
    /// The JSON schema of the envelope's `result` when it passes.
    pub output: &'static str,
    /// The schema of its `result` when it is refused after it began; else `null`.
    pub refused: Option<&'static str>,
}

impl OpSpec {
    pub(crate) fn requires_host(&self) -> bool {
        !self.hosts.is_empty() && !self.engine && self.without_host.is_none()
    }

    pub fn writes(&self) -> bool {
        !self.side_effects.is_empty()
    }

    pub(crate) fn usage_into(&self, out: &mut String) {
        out.push_str("exact ");
        out.push_str(self.verb);
        if !self.hosts.is_empty() {
            out.push_str(if self.requires_host() {
                " <host>"
            } else {
                " [host]"
            });
        }
        if let Some(t) = &self.target {
            out.push_str(if t.required { " <" } else { " [" });
            out.push_str(t.name);
            out.push(if t.required { '>' } else { ']' });
        }
        for a in self.args {
            out.push_str(if a.required { " " } else { " [" });
            out.push_str(if a.positional { "<" } else { "--" });
            out.push_str(a.name);
            if !a.positional {
                out.push_str(" <");
                out.push_str(a.kind.word());
            }
            out.push('>');
            if !a.required {
                out.push(']');
            }
        }
        for flag in self.flags {
            out.push_str(" [--");
            out.push_str(flag.name);
            out.push(']');
        }
    }

    /// `exact <verb> [<host>] [<target>] [--arg <type>]... [--flag]...`
    pub fn usage(&self) -> String {
        let mut out = String::with_capacity(64);
        self.usage_into(&mut out);
        out
    }
}
