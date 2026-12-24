//! `map_look`: one map's squares and marks, or the part of them inside a window.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runtime::entities::{
    map_adapter_error, read_matched_revision, validate_rev, AdapterCatalog,
    MAX_ENTITY_BATCH_RESPONSE_BYTES,
};
use crate::runtime::registry::{
    add, parse, require_non_empty, to_json, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::sdk::{EntityId, MapLook, PlatformAdapter};

/// The most squares one reply covers, across or down.
const MAX_WINDOW_SIDE: u16 = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLookResponse {
    pub project_id: String,
    pub rev: i64,
    /// `width` and `height` are the map's; `rows` and `marks` cover the window only.
    pub look: MapLook,
    pub window: MapWindow,
}

/// A rectangle of a map, in squares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapWindow {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapLookParams {
    project_id: String,
    map_id: String,
    rev: Option<i64>,
    x: Option<u16>,
    y: Option<u16>,
    width: Option<u16>,
    height: Option<u16>,
}

pub(super) fn register_map_command(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    let whole = |about: &str| json!({"type": "integer", "minimum": 0, "description": about});
    let side = |about: &str| json!({"type": "integer", "minimum": 1, "maximum": MAX_WINDOW_SIDE, "description": about});
    add(
        reg,
        "map_look",
        "Look at a map: which squares are open or solid, and who and what stands on them. A map larger than 128 by 128 squares needs a window. This changes nothing.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "map_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "map_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0},
                "x": whole("The window's left edge, in squares. Leave it out for 0."),
                "y": whole("The window's top edge, in squares. Leave it out for 0."),
                "width": side("Squares across, 1 to 128. Leave it out to reach the map's right edge."),
                "height": side("Squares down, 1 to 128. Leave it out to reach the map's bottom edge.")
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            async move {
                let r: MapLookParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.map_id, "map_id")?;
                validate_rev(r.rev)?;
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                let asked = [r.x, r.y, r.width, r.height];
                let mut look = game
                    .adapter
                    .map_look(&game.rom, &EntityId::from(r.map_id))
                    .map_err(map_adapter_error)?;
                check_answer(&look)?;
                let window = window_of(&look, asked)?;
                cut(&mut look, window);
                let reply = to_json(&MapLookResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    look,
                    window,
                })?;
                if reply.to_string().len() > MAX_ENTITY_BATCH_RESPONSE_BYTES {
                    return Err(RuntimeError::InvalidParams(
                        "This part of the map holds too much to show at once. Ask for a smaller window.".into(),
                    ));
                }
                Ok(reply)
            }
        },
    )
}

/// An adapter's answer is input too: nothing in it may fall outside the size it gave.
fn check_answer(look: &MapLook) -> Result<(), RuntimeError> {
    let square = |c| matches!(c, '.' | '#');
    let row_fits =
        |row: &String| row.chars().count() == usize::from(look.width) && row.chars().all(square);
    let fits = look.width > 0
        && look.height > 0
        && look.rows.len() == usize::from(look.height)
        && look.rows.iter().all(row_fits)
        && look
            .marks
            .iter()
            .all(|m| m.x < look.width && m.y < look.height);
    if fits {
        return Ok(());
    }
    Err(RuntimeError::Internal(
        "This map couldn't be read: what is on it doesn't match its size".into(),
    ))
}

/// What was asked for, with the rest of the map for whatever was left out.
fn window_of(
    look: &MapLook,
    [x, y, width, height]: [Option<u16>; 4],
) -> Result<MapWindow, RuntimeError> {
    let (x, y) = (x.unwrap_or(0), y.unwrap_or(0));
    let (across, down) = (look.width.saturating_sub(x), look.height.saturating_sub(y));
    let refuse = |why: String| Err(RuntimeError::InvalidParams(why));
    if width == Some(0) || height == Some(0) {
        return refuse("width and height must be at least 1".into());
    }
    let too_big = |side: Option<u16>| side.is_some_and(|side| side > MAX_WINDOW_SIDE);
    if too_big(width) || too_big(height) {
        return refuse(format!("width and height can be at most {MAX_WINDOW_SIDE}"));
    }
    let (wide, tall) = (width.unwrap_or(across), height.unwrap_or(down));
    if wide > MAX_WINDOW_SIDE || tall > MAX_WINDOW_SIDE {
        return refuse(format!(
            "This map is {} by {} squares, and you can see at most {MAX_WINDOW_SIDE} by {MAX_WINDOW_SIDE} at once. Ask for a window with x, y, width and height.",
            look.width, look.height
        ));
    }
    if across == 0 || down == 0 || wide > across || tall > down {
        return refuse(format!(
            "That window reaches outside the map, which is {} by {} squares",
            look.width, look.height
        ));
    }
    Ok(MapWindow {
        x,
        y,
        width: wide,
        height: tall,
    })
}

/// Keeps the squares and marks inside the window; marks keep their place on the map.
fn cut(look: &mut MapLook, window: MapWindow) {
    let rows = look.rows.iter().skip(window.y.into());
    let span = |row: &String| {
        let squares = row.chars().skip(window.x.into());
        squares.take(window.width.into()).collect()
    };
    look.rows = rows.take(window.height.into()).map(span).collect();
    let inside = |at: u16, from: u16, size: u16| at.checked_sub(from).is_some_and(|d| d < size);
    look.marks
        .retain(|m| inside(m.x, window.x, window.width) && inside(m.y, window.y, window.height));
}

#[cfg(test)]
#[path = "map_look_tests.rs"]
mod tests;
