//! The glyphs, icons and pictures a window painted, each kept whole in a texture of its own.
use anyhow::Result;
use gpui::{
    AtlasBackend, AtlasInvalidationFlag, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind,
    AtlasTile, Bounds, DevicePixels, PlatformAtlas, Point, Size, TileId,
};
use parking_lot::{Mutex, MutexGuard};
use std::{borrow::Cow, collections::HashMap};

pub struct Atlas {
    state: Mutex<AtlasState<Textures>>,
    invalidated: AtlasInvalidationFlag,
}

#[derive(Default)]
pub struct Textures {
    last: u32,
    held: HashMap<u32, Texture>,
}

pub struct Texture {
    width: i32,
    height: i32,
    channels: usize,
    bytes: Vec<u8>,
}

impl Default for Atlas {
    fn default() -> Self {
        let state = AtlasState::<Textures>::default();
        let invalidated = state.glyphs_invalidated_flag();
        Self {
            state: Mutex::new(state),
            invalidated,
        }
    }
}

impl Atlas {
    pub fn textures(&self) -> impl std::ops::Deref<Target = Textures> + '_ {
        MutexGuard::map(self.state.lock(), |state| &mut state.backend)
    }
}

impl Textures {
    pub fn of(&self, tile: &AtlasTile) -> Option<&Texture> {
        self.held.get(&tile.texture_id.index)
    }
}

impl Texture {
    /// What a linear sampler answers at a place counted in texels, each channel from 0 to 1.
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right_share, bottom_share) = (x - left, y - top);
        let (left, top) = (left as i32, top as i32);
        let mut mixed = [0.0; 4];
        for (at, share) in [
            ((left, top), (1.0 - right_share) * (1.0 - bottom_share)),
            ((left + 1, top), right_share * (1.0 - bottom_share)),
            ((left, top + 1), (1.0 - right_share) * bottom_share),
            ((left + 1, top + 1), right_share * bottom_share),
        ] {
            if share > 0.0 {
                let texel = self.texel(at.0, at.1);
                (0..4).for_each(|channel| mixed[channel] += texel[channel] * share);
            }
        }
        mixed
    }

    fn texel(&self, x: i32, y: i32) -> [f32; 4] {
        let (x, y) = (x.clamp(0, self.width - 1), y.clamp(0, self.height - 1));
        let at = (y * self.width + x) as usize * self.channels;
        let channel = |channel: usize| f32::from(self.bytes[at + channel]) / 255.0;
        match self.channels {
            1 => [channel(0); 4],
            _ => [channel(2), channel(1), channel(0), channel(3)],
        }
    }
}

impl AtlasBackend for Textures {
    fn insert(
        &mut self,
        kind: AtlasTextureKind,
        _: bool,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        self.last += 1;
        self.held.insert(
            self.last,
            Texture {
                width: size.width.0,
                height: size.height.0,
                channels: match kind {
                    AtlasTextureKind::Monochrome => 1,
                    AtlasTextureKind::Polychrome | AtlasTextureKind::Subpixel => 4,
                },
                bytes: bytes.to_vec(),
            },
        );
        Ok(AtlasTile {
            texture_id: AtlasTextureId {
                index: self.last,
                kind,
            },
            tile_id: TileId(self.last),
            padding: 0,
            bounds: Bounds {
                origin: Point::default(),
                size,
            },
        })
    }

    fn remove(&mut self, tile: AtlasTile) {
        self.held.remove(&tile.texture_id.index);
    }

    fn texture_bytes(&self, texture: AtlasTextureId) -> usize {
        self.held
            .get(&texture.index)
            .map_or(0, |texture| texture.bytes.len())
    }
}

impl PlatformAtlas for Atlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        self.state.lock().get_or_insert_with(key, build)
    }

    fn remove(&self, key: &AtlasKey) {
        self.state.lock().remove(key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        self.state.lock().remove_where(predicate);
    }

    fn texture_bytes(&self, texture: AtlasTextureId) -> usize {
        self.state.lock().texture_bytes(texture)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.invalidated.take()
    }

    fn contains(&self, key: &AtlasKey) -> bool {
        self.state.lock().contains(key)
    }
}
