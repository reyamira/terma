use std::fmt;

use super::Step;

#[derive(Clone, Copy, Debug, Default)]
enum Location {
    #[default]
    Empty,
    Target,
    Scope(usize),
}

#[derive(Clone, Copy, Debug)]
enum Position {
    Index(u32),
    Last,
}

/// Numeric selection details only: never retain provider or selector text.
#[derive(Clone, Copy, Debug, Default)]
pub(in super::super) struct MatchTrace {
    location: Location,
    role: Option<usize>,
    name: Option<usize>,
    has: Option<usize>,
    has_not: Option<usize>,
    position: Option<(Position, usize)>,
    matched: usize,
}

impl MatchTrace {
    pub(super) fn target(step: Step<'_>) -> Self {
        Self {
            location: Location::Target,
            role: step.role.map(|_| 0),
            name: step.name.map(|_| 0),
            has: step.has.map(|_| 0),
            has_not: step.has_not.map(|_| 0),
            ..Self::default()
        }
    }

    pub(super) fn scope(self, number: usize) -> Self {
        Self {
            location: Location::Scope(number),
            ..self
        }
    }

    pub(super) fn role_match(&mut self) {
        if let Some(count) = &mut self.role {
            *count += 1;
        }
    }

    pub(super) fn name_match(&mut self) {
        if let Some(count) = &mut self.name {
            *count += 1;
        }
    }

    pub(super) fn filtered(&mut self, required: bool, count: usize) {
        if required {
            self.has = Some(count);
        } else {
            self.has_not = Some(count);
        }
    }

    pub(super) fn finish(&mut self, step: Step<'_>, count: usize) {
        self.position = if step.last {
            Some((Position::Last, count))
        } else {
            step.index.map(|index| (Position::Index(index), count))
        };
        self.matched = if let Some((position, count)) = self.position {
            usize::from(match position {
                Position::Index(index) => (index as usize) < count,
                Position::Last => count > 0,
            })
        } else {
            count
        };
    }
}

impl fmt::Display for MatchTrace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.location {
            Location::Empty => return Ok(()),
            Location::Target => f.write_str("; target: ")?,
            Location::Scope(number) => write!(f, "; scope {number}: ")?,
        }
        let mut separator = "";
        for (name, count) in [
            ("role", self.role),
            ("name", self.name),
            ("has", self.has),
            ("hasNot", self.has_not),
        ] {
            if let Some(count) = count {
                write!(f, "{separator}{name} {count}")?;
                separator = ", ";
            }
        }
        if let Some((position, count)) = self.position {
            f.write_str(separator)?;
            match position {
                Position::Index(index) => write!(f, "index {index}")?,
                Position::Last => f.write_str("last")?,
            }
            if self.matched == 0 {
                let plural = if count == 1 { "" } else { "es" };
                write!(f, " out of range ({count} match{plural})")?;
            } else {
                write!(f, ": {}", self.matched)?;
            }
        } else if separator.is_empty() {
            write!(f, "{} matches", self.matched)?;
        }
        Ok(())
    }
}
