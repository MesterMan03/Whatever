use super::load;
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use std::io::Cursor;

fn fixture() -> (Value, Vec<u8>) {
    let count = 65537usize;
    let mut bin = Vec::new();
    for i in 0..count {
        let xyz: [f32; 3] = match i {
            1 => [1., 0., 0.],
            65536 => [0., 1., 0.],
            _ => [0.; 3],
        };
        for v in xyz {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let normals = bin.len();
    for _ in 0..count {
        for v in [0f32, 0., 1.] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let uv = bin.len();
    for _ in 0..count {
        for v in [0.2f32, 0.7] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let indices = bin.len();
    for i in [0u32, 1, 65536] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let png = bin.len();
    let mut image = Cursor::new(Vec::new());
    RgbaImage::from_pixel(1, 1, Rgba([255, 128, 0, 255]))
        .write_to(&mut image, ImageFormat::Png)
        .expect("PNG");
    bin.extend(image.into_inner());
    let primitive =
        json!({"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_1":2},"indices":3,"material":0});
    (
        json!({"asset":{"version":"2.0"},"scene":1,"scenes":[{"name":"part","nodes":[2]},{"name":"main","nodes":[0]}],
        "nodes":[{"name":"socket","translation":[2,3,4],"children":[1]},{"name":"first","scale":[-2,3,1],"mesh":0},{"name":"second","mesh":0}],
        "buffers":[{"byteLength":bin.len()}],"bufferViews":[{"buffer":0,"byteLength":normals},{"buffer":0,"byteOffset":normals,"byteLength":uv-normals},
            {"buffer":0,"byteOffset":uv,"byteLength":indices-uv},{"buffer":0,"byteOffset":indices,"byteLength":12},{"buffer":0,"byteOffset":png,"byteLength":bin.len()-png}],
        "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":count,"min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"type":"VEC3","count":count},{"bufferView":2,"componentType":5126,"type":"VEC2","count":count},
            {"bufferView":3,"componentType":5125,"type":"SCALAR","count":3}],
        "images":[{"bufferView":4,"mimeType":"image/png"}],"textures":[{"source":0}],
        "materials":[{"doubleSided":true,"pbrMetallicRoughness":{"baseColorFactor":[0.5,1.0,1.0,1.0],"baseColorTexture":{"index":0,"texCoord":1}}}],
        "meshes":[{"primitives":[primitive,{"attributes":{"POSITION":0,"NORMAL":1},"indices":3}]}]}),
        bin,
    )
}

fn pack(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(doc).expect("json");
    json.resize(json.len().next_multiple_of(4), b' ');
    let size = bin.len().next_multiple_of(4);
    let mut out = b"glTF".to_vec();
    for n in [
        2,
        (28 + json.len() + size) as u32,
        json.len() as u32,
        0x4e4f534a,
    ] {
        out.extend(n.to_le_bytes());
    }
    out.extend(json);
    out.extend((size as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

#[test]
fn imports_hierarchy_materials_and_real_32_bit_indices() {
    let (doc, bin) = fixture();
    let glb = pack(&doc, &bin);
    let m = load(&glb, None).expect("full model");
    assert_eq!(m.nodes.len(), 2);
    assert_eq!(m.nodes[1].parent, Some(0));
    assert_eq!(m.nodes[0].name, "socket");
    assert_eq!(m.nodes[1].primitives, 0..2);
    assert_eq!(m.vertices[65536].position, [2., 6., 4.]);
    assert_eq!(m.vertices[1].position, [0., 3., 4.]);
    assert_eq!(m.indices, [0, 65536, 1, 65537, 131073, 65538]);
    assert_eq!(m.vertices[0].tex_coords, [0.2, 0.7]);
    assert!(m.materials[0].double_sided);
    assert_eq!(m.materials[0].color.as_raw(), &[188, 128, 0, 255]);
    assert_eq!(m.materials[1].color.as_raw(), &[255; 4]);
    let part = load(&glb, Some("part")).expect("part");
    assert_eq!(part.nodes.len(), 1);
    assert_eq!(part.vertices[1].position, [1., 0., 0.]);
    assert!(
        load(&glb, Some("absent"))
            .err()
            .expect("missing scene")
            .to_string()
            .contains("absent")
    );
}
#[test]
fn corrupt_indices_report_the_node_and_primitive() {
    let (doc, mut bin) = fixture();
    let offset = doc["bufferViews"][3]["byteOffset"]
        .as_u64()
        .expect("offset") as usize;
    bin[offset..offset + 4].copy_from_slice(&85000u32.to_le_bytes());
    let err = load(&pack(&doc, &bin), None).err().expect("invalid index");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("first") && msg.contains("primitive 0") && msg.contains("index"),
        "{msg}"
    );
}

#[test]
fn cooked_named_scene_preserves_slots_hierarchy_and_joint_bindings() -> anyhow::Result<()> {
    use crate::cooking::{Artifact, Material};
    use crate::renderer::{
        CpuMesh, materials,
        skinning::{Influence, Joint, Skin},
    };
    let (mut doc, bin) = fixture();
    doc["materials"][0]["name"] = json!("pine");
    let mut mesh = load(&pack(&doc, &bin), Some("main"))?;
    mesh.optimize()?;
    assert_eq!(mesh.vertices.len(), 6);
    let offset = glam::Affine3A::from_translation(glam::vec3(3., -4., 5.));
    mesh.skins.push(Skin {
        first: 0,
        joints: vec![Joint {
            name: "arm".into(),
            offset,
        }],
        influences: vec![
            Influence {
                indices: [0; 4],
                weights: [1., 0., 0., 0.]
            };
            3
        ],
    });
    let bytes = mesh.encode()?.expect("portable mesh");
    let mut cached = CpuMesh::decode(&bytes)?;
    assert_eq!(cached.nodes[1].parent, Some(0));
    assert_eq!(
        cached.nodes[1].local_transform,
        mesh.nodes[1].local_transform
    );
    assert_eq!(cached.materials[0].name.as_deref(), Some("pine"));
    assert_eq!(cached.skins[0].joints[0].offset, offset);
    assert_eq!(cached.skins[0].joints[0].name, "arm");
    assert_eq!(cached.skins[0].influences[2].weights, [1., 0., 0., 0.]);
    let mat: Material = toml::from_str(
        "version=1\nlayer_channel=2\n[settings]\nsize=[4,4]\n[[layers]]\nname='birch'\ntexture='tree://a.png'\n[[layers]]\nname='pine'\ntexture='tree://b.png'\n",
    )?;
    assert_eq!(cached.vertices[3].color, mesh.vertices[3].color);
    // The unnamed primitive has white vertices. Its reserved channel must
    // resolve to layer zero unless the author supplied a valid layer ID.
    materials::map_layers(&mut cached, &mat)?;
    assert_eq!(cached.vertices[0].color[2], 1. / 255.);
    assert_eq!(cached.vertices[3].color, [1., 1., 0., 1.]);
    for v in &mut cached.vertices[3..] {
        v.color[2] = 1. / 255.;
    }
    materials::map_layers(&mut cached, &mat)?;
    assert_eq!(cached.vertices[3].color, [1., 1., 1. / 255., 1.]);
    assert!(CpuMesh::decode(&bytes[..bytes.len() - 1]).is_err());
    let mut bad = bytes;
    let end = bad.len();
    bad[end - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(CpuMesh::decode(&bad).is_err());
    Ok(())
}
