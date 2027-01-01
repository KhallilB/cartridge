//! Which of the three source layouts a folder has, from its structure and never its name.

use super::problem::{problem, Details};
use crate::sdk::{AuthoringDiagnostic, WorkspaceFiles};

pub(super) const MAP_GROUPS: &str = "data/maps/map_groups.json";
pub(super) const LAYOUTS: &str = "data/layouts/layouts.json";
pub(super) const CHARMAP: &str = "charmap.txt";
pub(super) const EVENT_MACROS: &str = "asm/macros/event.inc";
/// Includes every script file, in the order the game has them.
pub(super) const ALL_SCRIPTS: &str = "data/event_scripts.s";

const EXPANSION: &[&str] = &["include/constants/expansion.h", "include/config/battle.h"];
const EMERALD: &[&str] = &["src/battle_pyramid.c", "src/contest.c"];
const FIRE_RED: &[&str] = &["src/fame_checker.c", "src/help_system.c"];
/// What an edit is checked against, so none is possible without all of them.
const NEEDED_TO_EDIT: &[&str] = &[
    LAYOUTS,
    CHARMAP,
    EVENT_MACROS,
    ALL_SCRIPTS,
    "include/constants/event_objects.h",
    "include/constants/flags.h",
    "include/constants/vars.h",
    "Makefile",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flavor {
    Emerald,
    Expansion,
    FireRed,
}

impl Flavor {
    pub fn id(self) -> &'static str {
        match self {
            Self::Emerald => "pokeemerald",
            Self::Expansion => "pokeemerald-expansion",
            Self::FireRed => "pokefirered",
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Layout {
    pub flavor: Flavor,
    /// Files that must exist before anything can be edited, and don't.
    pub missing: Vec<&'static str>,
}

impl Layout {
    pub fn detect(files: &dyn WorkspaceFiles) -> Result<Self, String> {
        if !files.exists(MAP_GROUPS) {
            return Err(format!("This folder has no {MAP_GROUPS}"));
        }
        let all = |markers: &[&str]| markers.iter().all(|m| files.exists(m));
        let any = |markers: &[&str]| markers.iter().any(|m| files.exists(m));
        let flavor = match (any(EXPANSION), all(EMERALD), any(FIRE_RED)) {
            // The expansion may bring FireRed's files along, so its own two settle it.
            (true, true, _) if all(EXPANSION) => Flavor::Expansion,
            (false, true, false) => Flavor::Emerald,
            (false, false, true) if all(FIRE_RED) && !any(EMERALD) => Flavor::FireRed,
            (false, false, false) => {
                return Err("This folder has maps, but not the source files Cartridge tells these projects apart by".into())
            }
            _ => {
                return Err("This folder has only some of a project's source files, or a mix of several projects".into())
            }
        };
        let missing = NEEDED_TO_EDIT.iter().copied();
        Ok(Self {
            flavor,
            missing: missing.filter(|path| !files.exists(path)).collect(),
        })
    }

    pub fn why_read_only(&self) -> Option<String> {
        (!self.missing.is_empty()).then(|| {
            format!(
                "Read-only, because these files are missing: {}",
                self.missing.join(", ")
            )
        })
    }

    pub fn refuse_edits(&self) -> Result<(), Vec<AuthoringDiagnostic>> {
        match self.why_read_only() {
            None => Ok(()),
            Some(why) => Err(vec![problem(
                "WORKSPACE_READ_ONLY",
                None,
                why,
                "Restore the missing files, or open a complete checkout.",
            )
            .with("missing", self.missing.join(", "))]),
        }
    }
}

/// The reason to give when no layout matches.
pub(super) fn unmatched(reason: String) -> Vec<AuthoringDiagnostic> {
    vec![problem(
        "UNKNOWN_SOURCE_LAYOUT",
        None,
        reason,
        "Open the top folder of a pokeemerald, pokeemerald-expansion or pokefirered checkout.",
    )]
}
