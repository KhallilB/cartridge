//! `rom_pictures`: pictures from a game as raw pixels, for the app's own window.

use std::sync::Arc;

use tauri::ipc::Response;
use tauri::State;

use crate::runtime::entities::{read_matched_revision, validate_rev, AdapterCatalog};
use crate::runtime::registry::{ErrorPayload, RuntimeError};
use crate::runtime::writer::ProjectWriter;
use crate::sdk::{Picture, PlatformAdapter};

const COMMAND: &str = "rom_pictures";
const MAX_PICTURES: usize = 128;

/// Not a registry command: those reply in JSON and are offered to agents.
pub struct PictureReader {
    writer: ProjectWriter,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
}

impl PictureReader {
    pub fn new(
        writer: ProjectWriter,
        platform: Arc<dyn PlatformAdapter>,
        catalog: AdapterCatalog,
    ) -> Self {
        Self {
            writer,
            platform,
            catalog,
        }
    }

    async fn read(
        &self,
        project_id: &str,
        rev: i64,
        set: String,
        ids: Vec<u32>,
    ) -> Result<Vec<u8>, RuntimeError> {
        validate_rev(Some(rev))?;
        if !(1..=MAX_PICTURES).contains(&ids.len()) {
            return Err(RuntimeError::InvalidParams(format!(
                "Ask for 1 to {MAX_PICTURES} pictures at a time"
            )));
        }
        let game = read_matched_revision(
            COMMAND,
            &self.writer,
            &*self.platform,
            &self.catalog,
            project_id,
            Some(rev),
        )
        .await?;
        let draw = move || {
            let mut reply = Vec::new();
            for id in ids {
                append(&mut reply, game.adapter.picture(&game.rom, &set, id).ok());
            }
            reply
        };
        // Unpacking a whole grid would hold up everything else on this worker.
        tokio::task::spawn_blocking(draw)
            .await
            .map_err(|e| RuntimeError::Internal(format!("picture task failed: {e}")))
    }
}

/// Width and height as u16 LE, then RGBA. A picture that can't be read is 0 by 0.
fn append(reply: &mut Vec<u8>, picture: Option<Picture>) {
    let whole = picture.filter(|p| {
        let dots = usize::from(p.width) * usize::from(p.height);
        dots > 0 && dots.checked_mul(4) == Some(p.rgba.len())
    });
    let (width, height, rgba) = whole.map_or((0, 0, Vec::new()), |p| (p.width, p.height, p.rgba));
    reply.extend_from_slice(&width.to_le_bytes());
    reply.extend_from_slice(&height.to_le_bytes());
    reply.extend_from_slice(&rgba);
}

/// Each picture in the order asked for, laid out as `append` says.
#[tauri::command]
pub async fn rom_pictures(
    project_id: String,
    rev: i64,
    set: String,
    ids: Vec<u32>,
    state: State<'_, PictureReader>,
) -> Result<Response, ErrorPayload> {
    let pictures = state.read(&project_id, rev, set, ids).await;
    pictures.map(Response::new).map_err(|e| e.to_payload())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tauri::ipc::{InvokeResponseBody, IpcResponse};
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
    use tauri::{App, Manager};

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3_engine::tests::retail_emerald;
    use crate::runtime::entities::tests::{build_runtime, TempDir};
    use crate::runtime::preview::preview_tests::DungeonAdapter;
    use crate::runtime::registry::CommandRegistry;
    use crate::sdk::GameAdapter;

    type Pictures = Vec<(u16, u16, Vec<u8>)>;

    struct Studio {
        _dir: TempDir,
        commands: Arc<CommandRegistry>,
        app: App<MockRuntime>,
    }

    impl Studio {
        async fn open(label: &str, rom: &[u8], adapter: Arc<dyn GameAdapter>) -> Self {
            let dir = TempDir::new(label);
            let (commands, ctx) = build_runtime(&dir.0, Arc::clone(&adapter));
            let created = ctx.writer.create_project("p1", "Test game", rom).await;
            created.expect("create project");
            let app = mock_builder()
                .manage(PictureReader::new(
                    ctx.writer,
                    Arc::new(GbaPlatformAdapter::new()),
                    AdapterCatalog::new(vec![adapter]),
                ))
                .build(mock_context(noop_assets()))
                .expect("build app");
            Self {
                _dir: dir,
                commands,
                app,
            }
        }

        async fn dungeon(label: &str) -> Self {
            let adapter = Arc::new(DungeonAdapter::default());
            Self::open(label, &DungeonAdapter::rom(), adapter).await
        }

        async fn read(&self, rev: i64, set: &str, ids: Vec<u32>) -> Result<Pictures, ErrorPayload> {
            let state = self.app.state::<PictureReader>();
            let reply = rom_pictures("p1".into(), rev, set.into(), ids, state).await?;
            let InvokeResponseBody::Raw(bytes) = reply.body().expect("body") else {
                panic!("pictures must not be JSON");
            };
            Ok(split(&bytes))
        }
    }

    /// Reads the reply back the way the app does.
    fn split(mut bytes: &[u8]) -> Pictures {
        let mut pictures = Vec::new();
        while !bytes.is_empty() {
            let side = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
            let (width, height) = (side(0), side(2));
            let (rgba, rest) = bytes[4..].split_at(usize::from(width) * usize::from(height) * 4);
            pictures.push((width, height, rgba.to_vec()));
            bytes = rest;
        }
        pictures
    }

    #[tokio::test]
    async fn one_bad_picture_does_not_spoil_the_rest() {
        let studio = Studio::dungeon("pictures-bad").await;
        // The second is missing. The fourth has fewer pixels than its size needs.
        let pictures = studio.read(0, "monsters", vec![0, 99, 1, 2]).await;
        let sizes: Vec<_> = pictures
            .expect("pictures")
            .into_iter()
            .map(|(width, height, rgba)| (width, height, rgba.len()))
            .collect();
        assert_eq!(sizes, [(2, 1, 8), (0, 0, 0), (2, 1, 8), (0, 0, 0)]);
    }

    #[tokio::test]
    async fn refuses_no_ids_and_more_than_128() {
        let studio = Studio::dungeon("pictures-count").await;
        for ids in [vec![], vec![0; 129]] {
            let refused = studio.read(0, "monsters", ids).await.expect_err("refused");
            assert_eq!(refused.code, "INVALID_PARAMS");
            assert_eq!(refused.message, "Ask for 1 to 128 pictures at a time");
        }
        let most = studio.read(0, "monsters", vec![0; 128]).await;
        assert_eq!(most.expect("pictures").len(), 128);
        let missing = studio.read(7, "monsters", vec![0]).await;
        assert_eq!(missing.expect_err("no such version").code, "NOT_FOUND");
    }

    #[tokio::test]
    async fn a_game_that_is_not_pokemon_gets_pictures() {
        let studio = Studio::dungeon("pictures-dungeon").await;
        let pictures = studio.read(0, "monsters", vec![1, 0]).await;
        assert_eq!(
            pictures.expect("pictures"),
            [
                (2, 1, vec![1, 0, 0, 255, 0, 0, 0, 0]),
                (2, 1, vec![0, 0, 0, 255, 0, 0, 0, 0]),
            ]
        );
    }

    #[test]
    fn agents_are_not_offered_pictures() {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let studio = runtime.block_on(Studio::dungeon("pictures-agents"));
        let commands = studio.commands.list_commands(&Default::default());
        assert!(commands.iter().any(|c| c.name == "change_preview"));
        assert!(!commands.iter().any(|c| c.name.contains("picture")));
    }

    #[tokio::test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    async fn every_retail_picture_arrives_through_the_command() {
        let (rom, adapter) = retail_emerald();
        let adapter = Arc::new(adapter);
        let studio = Studio::open("pictures-retail", &rom, adapter.clone()).await;
        for (set, count) in [("trainers", 93u32), ("species", 412)] {
            let ids: Vec<u32> = (0..count).collect();
            let mut read = 0;
            for some in ids.chunks(MAX_PICTURES) {
                let start = Instant::now();
                let pictures = studio.read(0, set, some.to_vec()).await.expect("pictures");
                println!("{set}: {} pictures in {:.1?}", some.len(), start.elapsed());
                assert_eq!(pictures.len(), some.len());
                for (&id, (width, height, rgba)) in some.iter().zip(pictures) {
                    let drawn = adapter.picture(&rom, set, id).expect("picture");
                    assert_eq!((width, height), (64, 64), "{set} {id}");
                    assert!(rgba == drawn.rgba, "{set} {id}");
                    read += 1;
                }
            }
            println!("{set}: {read} of {count} read");
            assert_eq!(read, count);
            let past_the_end = studio.read(0, set, vec![count]).await.expect("reply");
            assert_eq!(past_the_end, [(0, 0, Vec::new())]);
        }
        let start = Instant::now();
        studio.read(0, "trainers", vec![0]).await.expect("picture");
        println!("one picture in {:.1?}", start.elapsed());
    }
}
