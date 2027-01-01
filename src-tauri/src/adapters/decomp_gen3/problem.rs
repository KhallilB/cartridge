use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, WorkspaceResult};

pub(super) fn problem(
    code: &str,
    field_path: Option<&str>,
    message: impl Into<String>,
    suggested_fix: impl Into<String>,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: None,
        field_path: field_path.map(str::to_string),
        message: message.into(),
        constraints: Default::default(),
        suggested_fix: Some(suggested_fix.into()),
    }
}

pub(super) trait Details: Sized {
    fn with(self, key: &str, value: impl ToString) -> Self;
    fn severity(self, severity: DiagnosticSeverity) -> Self;
}

impl Details for AuthoringDiagnostic {
    fn with(mut self, key: &str, value: impl ToString) -> Self {
        self.constraints.insert(key.into(), value.to_string());
        self
    }

    fn severity(mut self, severity: DiagnosticSeverity) -> Self {
        self.severity = severity;
        self
    }
}

pub(super) fn line_of(text: &str, offset: usize) -> usize {
    let before = text.as_bytes().get(..offset).unwrap_or(text.as_bytes());
    before
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        .saturating_add(1)
}

/// A file whose structure can't be followed exactly, so nothing in it is changed.
pub(super) fn unreadable(
    path: &str,
    line: usize,
    why: impl std::fmt::Display,
) -> AuthoringDiagnostic {
    problem(
        "UNSUPPORTED_SOURCE_LAYOUT",
        None,
        format!("{path}:{line}: {why}"),
        "Edit this part of the file by hand; Cartridge changes only what it can place exactly.",
    )
    .with("file", path)
    .with("line", line)
}

pub(super) fn missing_file(path: &str) -> AuthoringDiagnostic {
    problem(
        "SOURCE_FILE_MISSING",
        None,
        format!("This folder has no {path}."),
        "Restore the file, or open a complete checkout.",
    )
    .with("file", path)
}

/// Adds the problems to `all` so checking can go on, and gives the value when there is one.
pub(super) fn keep<T>(all: &mut Vec<AuthoringDiagnostic>, result: WorkspaceResult<T>) -> Option<T> {
    result.map_err(|problems| all.extend(problems)).ok()
}
