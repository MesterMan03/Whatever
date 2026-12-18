//! Short-lived arguments into Wasm linear memory. The host checks and copies each
//! range synchronously. It never keeps a guest pointer or calls back into JS.
use super::{MAX_BUFFER, response};
use rquickjs::{Ctx, Error, Exception, Object, Result, TypedArray, function::Func};

#[link(wasm_import_module = "whatever")]
unsafe extern "C" {
    fn scalar(
        ep: *const u8,
        en: usize,
        kp: *const u8,
        kn: usize,
        instance: u64,
        field: i32,
        value: f64,
    ) -> i32;
    fn pose(p: *const u8, n: usize, field: i32, x: f32, y: f32, z: f32, w: f32) -> i32;
    fn read_pose(p: *const u8, n: usize, world: i32) -> i32;
    fn move_many(p: *const u8, n: usize) -> i32;
    fn graphics_write(p: *const u8, n: usize, v: *const u8, len: usize) -> i32;
    fn read_columns(p: *const u8, n: usize) -> i32;
    fn commit_columns(p: *const u8, n: usize, v: *const u8, len: usize) -> i32;
    fn component_sync(p: *const u8, n: usize) -> i32;
}

fn receive(ctx: &Ctx<'_>, size: i32) -> Result<Vec<u8>> {
    if size == 0 {
        return Ok(Vec::new());
    }
    let len = size.unsigned_abs() as usize;
    if len > MAX_BUFFER {
        return Err(Error::Unknown);
    }
    let mut buffer = vec![0; len];
    // The guest owns the full destination slice for the duration of this call.
    if unsafe { response(buffer.as_mut_ptr(), len) } != len as i32 {
        return Err(Error::Unknown);
    }
    if size < 0 {
        return Err(Exception::throw_message(
            ctx,
            &String::from_utf8_lossy(&buffer),
        ));
    }
    Ok(buffer)
}

fn set_field(
    ctx: Ctx<'_>,
    entity: String,
    kind: String,
    instance: String,
    field: i32,
    value: f64,
) -> Result<()> {
    let incarnation = instance.parse::<u64>().map_err(|_| Error::Unknown)?;
    let size = unsafe {
        scalar(
            entity.as_ptr(),
            entity.len(),
            kind.as_ptr(),
            kind.len(),
            incarnation,
            field,
            value,
        )
    };
    receive(&ctx, size).map(|_| ())
}
fn write_pose(
    ctx: Ctx<'_>,
    entity: String,
    field: i32,
    x: f64,
    y: f64,
    z: f64,
    w: f64,
) -> Result<String> {
    let size = unsafe {
        pose(
            entity.as_ptr(),
            entity.len(),
            field,
            x as f32,
            y as f32,
            z as f32,
            w as f32,
        )
    };
    String::from_utf8(receive(&ctx, size)?).map_err(|_| Error::Unknown)
}
fn upload(ctx: Ctx<'_>, request: String, view: TypedArray<u8>) -> Result<()> {
    // Both ranges remain borrowed with no reentry until the host copy completes.
    let size = unsafe {
        let bytes = view.as_bytes().ok_or(Error::Unknown)?;
        graphics_write(request.as_ptr(), request.len(), bytes.as_ptr(), bytes.len())
    };
    receive(&ctx, size).map(|_| ())
}
fn batch(ctx: Ctx<'_>, view: TypedArray<u8>) -> Result<String> {
    // No JS is allowed to resize or detach the backing ArrayBuffer during this borrow.
    let size = unsafe {
        let bytes = view.as_bytes().ok_or(Error::Unknown)?;
        move_many(bytes.as_ptr(), bytes.len())
    };
    String::from_utf8(receive(&ctx, size)?).map_err(|_| Error::Unknown)
}
fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
    let (a, b) = bytes.split_at_checked(N).ok_or(Error::Unknown)?;
    *bytes = b;
    a.try_into().map_err(|_| Error::Unknown)
}
fn read<'js>(ctx: Ctx<'js>, entity: String, world: bool) -> Result<Option<Object<'js>>> {
    let size = unsafe { read_pose(entity.as_ptr(), entity.len(), i32::from(world)) };
    if size == 0 {
        return Ok(None);
    }
    let bytes = receive(&ctx, size)?;
    let mut rest = bytes.as_slice();
    let instance = u64::from_le_bytes(take(&mut rest)?);
    let mut coords = [0f64; 10];
    for v in &mut coords {
        *v = f32::from_le_bytes(take(&mut rest)?) as f64;
    }
    let row = Object::new(ctx.clone())?;
    let data = Object::new(ctx)?;
    data.set("position", coords[..3].to_vec())?;
    data.set("rotation", coords[3..7].to_vec())?;
    data.set("scale", coords[7..].to_vec())?;
    row.set("data", data)?;
    // Match JSON and packed query rows for transforms added implicitly by physics.
    if instance == 0 {
        row.set("instance_id", rquickjs::Null)?;
    } else {
        row.set("instance_id", instance.to_string())?;
    }
    if world {
        let mut ids = Vec::new();
        while !rest.is_empty() {
            let index = u32::from_le_bytes(take(&mut rest)?);
            let generation = u32::from_le_bytes(take(&mut rest)?);
            ids.push(format!("{index}:{generation}"));
        }
        row.set("ancestors", ids)?;
    }
    Ok(Some(row))
}
fn sync<'js>(ctx: Ctx<'js>, versions: String) -> Result<Option<Object<'js>>> {
    let size = unsafe { component_sync(versions.as_ptr(), versions.len()) };
    packet(ctx, size)
}
fn columns<'js>(ctx: Ctx<'js>, request: String) -> Result<Option<Object<'js>>> {
    let size = unsafe { read_columns(request.as_ptr(), request.len()) };
    packet(ctx, size)
}
fn commit(ctx: Ctx<'_>, request: String, view: TypedArray<f64>) -> Result<()> {
    // No script runs or can detach the array before the host copies this view.
    let bytes = unsafe { view.as_bytes() }.ok_or(Error::Unknown)?;
    let size =
        unsafe { commit_columns(request.as_ptr(), request.len(), bytes.as_ptr(), bytes.len()) };
    receive(&ctx, size).map(|_| ())
}
fn packet<'js>(ctx: Ctx<'js>, size: i32) -> Result<Option<Object<'js>>> {
    if size == 0 {
        return Ok(None);
    }
    let bytes = receive(&ctx, size)?;
    let mut rest = bytes.as_slice();
    let len = u32::from_le_bytes(take(&mut rest)?) as usize;
    let (meta, values) = rest.split_at_checked(len).ok_or(Error::Unknown)?;
    let mut numbers = Vec::with_capacity(values.len() / 8);
    let mut values = values;
    while !values.is_empty() {
        numbers.push(f64::from_le_bytes(take(&mut values)?));
    }
    let packet = Object::new(ctx.clone())?;
    packet.set(
        "meta",
        std::str::from_utf8(meta).map_err(|_| Error::Unknown)?,
    )?;
    packet.set("values", TypedArray::new(ctx, numbers)?)?;
    Ok(Some(packet))
}
pub(super) fn install(ctx: &Ctx<'_>) -> Result<()> {
    let globals = ctx.globals();
    globals.set("__writeScalar", Func::from(set_field))?;
    globals.set("__writePose", Func::from(write_pose))?;
    globals.set("__readPose", Func::from(read))?;
    globals.set("__moveMany", Func::from(batch))?;
    globals.set("__graphicsWrite", Func::from(upload))?;
    globals.set("__readColumns", Func::from(columns))?;
    globals.set("__commitColumns", Func::from(commit))?;
    globals.set("__componentSync", Func::from(sync))?;
    Ok(())
}
