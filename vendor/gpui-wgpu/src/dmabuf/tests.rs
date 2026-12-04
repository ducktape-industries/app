use super::*;

const LINEAR: u64 = 0;
const TILED: u64 = 0x0200_0000_0000_1b14;
const COPIED_FROM: vk::FormatFeatureFlags = vk::FormatFeatureFlags::TRANSFER_SRC;

fn offer(
    modifier: u64,
    planes: u32,
    features: vk::FormatFeatureFlags,
) -> vk::DrmFormatModifierPropertiesEXT {
    vk::DrmFormatModifierPropertiesEXT {
        drm_format_modifier: modifier,
        drm_format_modifier_plane_count: planes,
        drm_format_modifier_tiling_features: features,
    }
}

fn extent(width: u32, height: u32) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth: 1,
    }
}

fn answer(
    max: vk::Extent3D,
    features: vk::ExternalMemoryFeatureFlags,
) -> Option<(vk::ImageFormatProperties, vk::ExternalMemoryProperties)> {
    let image = vk::ImageFormatProperties {
        max_extent: max,
        ..Default::default()
    };
    let memory = vk::ExternalMemoryProperties {
        external_memory_features: features,
        ..Default::default()
    };
    Some((image, memory))
}

#[test]
fn a_modifier_the_device_offers_with_the_frames_planes_is_taken() {
    let offered = [offer(LINEAR, 1, COPIED_FROM), offer(TILED, 2, COPIED_FROM)];
    assert_eq!(modifier_offered(TILED, 2, &offered), Ok(()));
    assert_eq!(modifier_offered(LINEAR, 1, &offered), Ok(()));
}

#[test]
fn a_modifier_the_device_does_not_offer_is_refused() {
    let offered = [offer(LINEAR, 1, COPIED_FROM)];
    assert_eq!(
        modifier_offered(TILED, 1, &offered),
        Err(DmabufRefusal::ModifierNotOffered { modifier: TILED })
    );
    assert_eq!(
        modifier_offered(LINEAR, 1, &[]),
        Err(DmabufRefusal::ModifierNotOffered { modifier: LINEAR })
    );
}

#[test]
fn a_frame_with_other_planes_than_its_modifier_lays_out_is_refused() {
    let offered = [offer(TILED, 2, COPIED_FROM)];
    assert_eq!(
        modifier_offered(TILED, 1, &offered),
        Err(DmabufRefusal::PlaneCount {
            modifier: TILED,
            offered: 2,
            given: 1,
        })
    );
    assert_eq!(
        modifier_offered(TILED, 3, &offered),
        Err(DmabufRefusal::PlaneCount {
            modifier: TILED,
            offered: 2,
            given: 3,
        })
    );
}

#[test]
fn a_modifier_whose_images_cannot_be_copied_from_is_refused() {
    let offered = [offer(TILED, 1, vk::FormatFeatureFlags::SAMPLED_IMAGE)];
    assert_eq!(
        modifier_offered(TILED, 1, &offered),
        Err(DmabufRefusal::NotCopiedFrom { modifier: TILED })
    );
}

#[test]
fn an_image_the_device_imports_at_its_size_is_taken() {
    let max = extent(16384, 16384);
    let imported = answer(max, vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    assert_eq!(image_importable(TILED, extent(1920, 1080), imported), Ok(()));
    let imported = answer(max, vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    assert_eq!(image_importable(TILED, max, imported), Ok(()));
}

#[test]
fn an_image_the_device_does_not_import_is_refused() {
    let refused = Err(DmabufRefusal::NotImportable { modifier: TILED });
    let max = extent(16384, 16384);
    assert_eq!(image_importable(TILED, extent(1920, 1080), None), refused);
    let exported_only = answer(max, vk::ExternalMemoryFeatureFlags::EXPORTABLE);
    assert_eq!(
        image_importable(TILED, extent(1920, 1080), exported_only),
        refused
    );
    let too_wide = answer(extent(1024, 16384), vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    assert_eq!(image_importable(TILED, extent(1920, 1080), too_wide), refused);
    let too_tall = answer(extent(16384, 1024), vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    assert_eq!(image_importable(TILED, extent(1920, 1080), too_tall), refused);
}

#[test]
fn an_image_its_dmabuf_holds_is_taken() {
    assert_eq!(memory_covered(8_294_400, 8_294_400), Ok(()));
    assert_eq!(memory_covered(8_294_400, 8_388_608), Ok(()));
}

#[test]
fn an_image_larger_than_its_dmabuf_is_refused() {
    assert_eq!(
        memory_covered(8_437_760, 8_294_400),
        Err(DmabufRefusal::BufferTooSmall {
            needed: 8_437_760,
            held: 8_294_400,
        })
    );
}
