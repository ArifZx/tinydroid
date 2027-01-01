//! ASTC for cards that do not know it: the app hears that the card does, its images are plain RGBA, and what it copies into
//! them is decoded (`gl/astc.rs`). The app may fill its buffer after it has recorded the copy, so the commands copy from a
//! buffer of our own, which is filled when they are submitted. Not yet: copies out of such an image or between two of them.
use super::*;
use crate::gl::astc;

/// VK_FORMAT_ASTC_4x4_UNORM_BLOCK to ..._12x12_SRGB_BLOCK: the format of OpenGL for it, and the plain one that stands in
fn format(f: u32) -> Option<(u32, u32)> {
    let k = f.checked_sub(157).filter(|k| *k < 28)?;
    Some((0x93b0 + k / 2 + 32 * (k & 1), if k & 1 != 0 { 43 } else { 37 }))
}

/// What one command copies from a buffer of the app into one of ours
struct Job { src: u64, to: u64, format: u32, regions: Vec<[u32; 14]> }
struct Copy { dev: u64, buf: u64, mem: u64, map: u64, job: Job }
#[derive(Default)]
struct Cmd { dev: u64, pool: u64, copies: Vec<Copy>, children: Vec<u64> }
#[derive(Default)]
struct State {
    /// Devices whose card does not know ASTC
    devs: HashSet<u64>,
    images: HashMap<u64, u32>,
    /// Memory of each buffer, and where in it
    buffers: HashMap<u64, (u64, u64)>,
    /// What the app has mapped: where, from which place of the memory
    maps: HashMap<u64, (u64, u64)>,
    cmds: HashMap<u64, Cmd>,
}
static mut STATE: Option<State> = None;
#[allow(static_mut_refs)]
fn t() -> &'static mut State { unsafe { STATE.get_or_insert_with(State::default) } }

fn lacks(phys: u64) -> bool {
    let Some(v) = st() else { return false };
    let mut f = [0u32; 55];
    v.call(c"vkGetPhysicalDeviceFeatures", &[phys, f.as_mut_ptr() as u64]);
    f[21] == 0
}

// ---- what the card is said to know ----
pub(super) fn features(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (phys, p) = (c.cpu.x[0], c.cpu.x[1]);
    pass(vm, c)?;
    if lacks(phys) { w32(p + 84, 1); }
    Ok(0)
}
pub(super) fn features2(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (phys, p) = (c.cpu.x[0], c.cpu.x[1]);
    pass(vm, c)?;
    if lacks(phys) { w32(p + 100, 1); }
    Ok(0)
}
pub(super) fn format_properties(vm: &mut Vm, c: &mut Ctx) -> NRes {
    if let Some((_, plain)) = format(c.cpu.x[1] as u32) { if lacks(c.cpu.x[0]) { c.cpu.x[1] = plain as u64; } }
    pass(vm, c)
}
pub(super) fn image_format_properties2(vm: &mut Vm, c: &mut Ctx) -> NRes {
    // VkPhysicalDeviceImageFormatInfo2: sType, pNext, format, type, tiling, usage, flags
    let mut info = [0u32; 10];
    unsafe { std::ptr::copy_nonoverlapping(c.cpu.x[1] as usize as *const u32, info.as_mut_ptr(), 9); }
    let info = S8::<10>(info);
    if let Some((_, plain)) = format(info.0[4]) { if lacks(c.cpu.x[0]) { let mut i = info; i.0[4] = plain; c.cpu.x[1] = i.p(); return pass(vm, c); } }
    pass(vm, c)
}

/// The app asks for the feature that the card does not have: the driver must not hear of it. Gives back what has to be put back.
pub(super) fn hide(phys: u64, info: &mut [u64; 9], features: &mut [u32; 55]) -> Vec<u64> {
    let mut undo = vec![];
    if !lacks(phys) { return undo; }
    if info[8] != 0 {
        unsafe { std::ptr::copy_nonoverlapping(info[8] as usize as *const u32, features.as_mut_ptr(), 55); }
        features[21] = 0;
        info[8] = features.as_ptr() as u64;
    }
    // VkPhysicalDeviceFeatures2 in the chain
    let mut p = info[1];
    while p != 0 {
        if r32(p) == 1_000_059_000 && r32(p + 100) != 0 { w32(p + 100, 0); undo.push(p + 100); }
        p = r64(p + 8);
    }
    undo
}
pub(super) fn device(d: u64, phys: u64) { if lacks(phys) { t().devs.insert(d); } }

// ---- images ----
pub(super) fn create_image(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, ci, out) = (c.cpu.x[0], c.cpu.x[1], c.cpu.x[3]);
    c.cpu.x[2] = 0;
    let found = if ci != 0 && t().devs.contains(&d) { format(r32(ci + 24)) } else { None };
    let Some((gl, plain)) = found else { return pass(vm, c) };
    // VkImageCreateInfo, without its chain: a list of formats there would name ASTC
    let mut info = [0u64; 11];
    unsafe { std::ptr::copy_nonoverlapping(ci as usize as *const u8, info.as_mut_ptr() as *mut u8, 88); }
    info[1] = 0;
    info[3] = info[3] & !0xffff_ffff | plain as u64;
    // no views of single blocks
    info[2] &= !0x80;
    c.cpu.x[1] = info.as_ptr() as u64;
    let r = pass(vm, c)?;
    if r as i32 == SUCCESS { t().images.insert(r64(out), gl); }
    Ok(r)
}
pub(super) fn destroy_image(vm: &mut Vm, c: &mut Ctx) -> NRes {
    c.cpu.x[2] = 0;
    t().images.remove(&c.cpu.x[1]);
    pass(vm, c)
}
pub(super) fn create_view(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, ci) = (c.cpu.x[0], c.cpu.x[1]);
    c.cpu.x[2] = 0;
    let found = if ci != 0 && t().devs.contains(&d) { format(r32(ci + 36)) } else { None };
    let Some((_, plain)) = found else { return pass(vm, c) };
    let mut info = [0u64; 10];
    unsafe { std::ptr::copy_nonoverlapping(ci as usize as *const u8, info.as_mut_ptr() as *mut u8, 80); }
    info[4] = info[4] & 0xffff_ffff | (plain as u64) << 32;
    c.cpu.x[1] = info.as_ptr() as u64;
    pass(vm, c)
}

// ---- where the data of a buffer is ----
pub(super) fn map(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (mem, offset, out) = (c.cpu.x[1], c.cpu.x[2], c.cpu.x[5]);
    let r = pass(vm, c)?;
    if r as i32 == SUCCESS { t().maps.insert(mem, (r64(out), offset)); }
    Ok(r)
}
pub(super) fn unmap(vm: &mut Vm, c: &mut Ctx) -> NRes { t().maps.remove(&c.cpu.x[1]); pass(vm, c) }
pub(super) fn free(vm: &mut Vm, c: &mut Ctx) -> NRes { c.cpu.x[2] = 0; t().maps.remove(&c.cpu.x[1]); pass(vm, c) }
pub(super) fn bind(vm: &mut Vm, c: &mut Ctx) -> NRes { t().buffers.insert(c.cpu.x[1], (c.cpu.x[2], c.cpu.x[3])); pass(vm, c) }
pub(super) fn bind2(vm: &mut Vm, c: &mut Ctx) -> NRes {
    // VkBindBufferMemoryInfo: sType, pNext, buffer, memory, offset
    for k in 0..c.cpu.x[1] & 0xffff_ffff { let p = c.cpu.x[2] + k * 40; t().buffers.insert(r64(p + 16), (r64(p + 24), r64(p + 32))); }
    pass(vm, c)
}
pub(super) fn destroy_buffer(vm: &mut Vm, c: &mut Ctx) -> NRes { c.cpu.x[2] = 0; t().buffers.remove(&c.cpu.x[1]); pass(vm, c) }

// ---- command buffers ----
fn drop_copies(cmd: &mut Cmd) {
    cmd.children.clear();
    let Some(v) = st() else { return };
    for x in cmd.copies.drain(..) {
        v.call(c"vkDestroyBuffer", &[x.dev, x.buf, 0]);
        v.call(c"vkFreeMemory", &[x.dev, x.mem, 0]);
    }
}
pub(super) fn allocate_cmds(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, info, out) = (c.cpu.x[0], c.cpu.x[1], c.cpu.x[2]);
    let r = pass(vm, c)?;
    if r as i32 == SUCCESS && t().devs.contains(&d) {
        // VkCommandBufferAllocateInfo: sType, pNext, pool, level, count
        for k in 0..r32(info + 28) as u64 { t().cmds.insert(r64(out + k * 8), Cmd { dev: d, pool: r64(info + 16), ..Cmd::default() }); }
    }
    Ok(r)
}
pub(super) fn free_cmds(vm: &mut Vm, c: &mut Ctx) -> NRes {
    for k in 0..c.cpu.x[2] & 0xffff_ffff { if let Some(mut x) = t().cmds.remove(&r64(c.cpu.x[3] + k * 8)) { drop_copies(&mut x); } }
    pass(vm, c)
}
pub(super) fn begin_cmd(vm: &mut Vm, c: &mut Ctx) -> NRes { if let Some(x) = t().cmds.get_mut(&c.cpu.x[0]) { drop_copies(x); } pass(vm, c) }
pub(super) fn reset_pool(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, pool) = (c.cpu.x[0], c.cpu.x[1]);
    for x in t().cmds.values_mut().filter(|x| x.dev == d && x.pool == pool) { drop_copies(x); }
    pass(vm, c)
}
pub(super) fn destroy_pool(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, pool) = (c.cpu.x[0], c.cpu.x[1]);
    c.cpu.x[2] = 0;
    t().cmds.retain(|_, x| { let gone = x.dev == d && x.pool == pool; if gone { drop_copies(x); } !gone });
    pass(vm, c)
}
pub(super) fn execute(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (cb, n, list) = (c.cpu.x[0], c.cpu.x[1] & 0xffff_ffff, c.cpu.x[2]);
    if let Some(x) = t().cmds.get_mut(&cb) { x.children.extend((0..n).map(|k| r64(list + k * 8))); }
    pass(vm, c)
}
/// Bytes that a region takes once it is decoded
fn decoded(r: &[u32; 14]) -> u64 { r[11] as u64 * r[12] as u64 * (r[13] * r[7]) as u64 * 4 }
pub(super) fn copy_to_image(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (cb, src, image, n, list) = (c.cpu.x[0], c.cpu.x[1], c.cpu.x[2], c.cpu.x[4] & 0xffff_ffff, c.cpu.x[5]);
    let Some(&format) = t().images.get(&image) else { return pass(vm, c) };
    let (Some(v), Some(d)) = (st(), t().cmds.get(&cb).map(|x| x.dev)) else { return Ok(0) };
    // VkBufferImageCopy: offset, row length, image height, aspect, level, first layer, layers, place, extent
    let regions: Vec<[u32; 14]> = (0..n).map(|k| std::array::from_fn(|i| r32(list + k * 56 + i as u64 * 4))).collect();
    let size: u64 = regions.iter().map(decoded).sum();
    if size == 0 { return Ok(0); }
    let info: [u64; 7] = [12, 0, 0, size, 1, 0, 0];
    let mut x = Copy { dev: d, buf: 0, mem: 0, map: 0, job: Job { src, to: 0, format, regions } };
    let mut req = [0u64; 3];
    let mut ok = v.call(c"vkCreateBuffer", &[d, info.as_ptr() as u64, 0, &mut x.buf as *mut u64 as u64]) as i32 == SUCCESS;
    if ok {
        v.call(c"vkGetBufferMemoryRequirements", &[d, x.buf, req.as_mut_ptr() as u64]);
        match memory(v, d, &req, &[2 | 4]) { Some(m) => x.mem = m, None => ok = false }
    }
    ok = ok && v.call(c"vkBindBufferMemory", &[d, x.buf, x.mem, 0]) as i32 == SUCCESS;
    ok = ok && v.call(c"vkMapMemory", &[d, x.mem, 0, u64::MAX, 0, &mut x.map as *mut u64 as u64]) as i32 == SUCCESS;
    if !ok {
        v.call(c"vkDestroyBuffer", &[d, x.buf, 0]);
        v.call(c"vkFreeMemory", &[d, x.mem, 0]);
        vm.log(5, "vulkan", "no memory to decode a texture into");
        return Ok(0);
    }
    x.job.to = x.map;
    // the same regions out of our buffer, rows without gaps
    let mut at = 0u64;
    let ours: Vec<[u32; 14]> = x.job.regions.iter().map(|r| { let mut o = *r; (o[0], o[1], o[2], o[3]) = (lo(at), hi(at), 0, 0); at += decoded(r); o }).collect();
    c.cpu.x[1] = x.buf;
    c.cpu.x[5] = ours.as_ptr() as u64;
    if let Some(cmd) = t().cmds.get_mut(&cb) { cmd.copies.push(x); }
    pass(vm, c)
}

/// Decodes what one command is going to copy, out of the buffer as it is now
fn fill(v: &mut Vk, d: u64, job: &Job) -> Option<()> {
    let &(mem, bound) = t().buffers.get(&job.src)?;
    let (base, ours) = match t().maps.get(&mem) {
        Some(&(p, from)) => (p.wrapping_sub(from), false),
        None => { let mut p = 0u64; if v.call(c"vkMapMemory", &[d, mem, 0, u64::MAX, 0, &mut p as *mut u64 as u64]) as i32 != SUCCESS { return None; } (p, true) }
    };
    let (bw, bh, _) = astc::shape(job.format)?;
    let mut to = job.to;
    for r in &job.regions {
        let (w, h, slices) = (r[11] as usize, r[12] as usize, (r[13] * r[7]) as usize);
        let row = (if r[2] == 0 { w } else { r[2] as usize }).div_ceil(bw) * 16;
        let slice = row * (if r[3] == 0 { h } else { r[3] as usize }).div_ceil(bh);
        let (line, lines) = (w.div_ceil(bw) * 16, h.div_ceil(bh));
        for z in 0..slices {
            let start = base.wrapping_add(bound + (r[0] as u64 | (r[1] as u64) << 32) + (z * slice) as u64);
            let mut blocks = Vec::with_capacity(line * lines);
            for y in 0..lines { blocks.extend_from_slice(unsafe { std::slice::from_raw_parts((start as usize + y * row) as *const u8, line) }); }
            let px = astc::picture(job.format, w, h, &blocks)?;
            unsafe { std::ptr::copy_nonoverlapping(px.as_ptr(), to as usize as *mut u8, px.len()); }
            to += px.len() as u64;
        }
    }
    if ours { v.call(c"vkUnmapMemory", &[d, mem]); }
    Some(())
}
pub(super) fn submit(vm: &mut Vm, c: &mut Ctx) -> NRes {
    // VkSubmitInfo: ..., the number of command buffers at 40, their list at 48
    for k in 0..c.cpu.x[1] & 0xffff_ffff {
        let s = c.cpu.x[2] + k * 72;
        for i in 0..r32(s + 40) as u64 {
            let cb = r64(r64(s + 48) + i * 8);
            let Some(x) = t().cmds.get(&cb) else { continue };
            for cb in std::iter::once(cb).chain(x.children.iter().copied()) {
                let (Some(v), Some(x)) = (st(), t().cmds.get(&cb)) else { continue };
                for copy in &x.copies { if fill(v, x.dev, &copy.job).is_none() { vm.log(5, "vulkan", "a texture could not be read"); } }
            }
        }
    }
    pass(vm, c)
}

pub(super) fn destroy_device(d: u64) {
    t().cmds.retain(|_, x| { let gone = x.dev == d; if gone { drop_copies(x); } !gone });
    t().devs.remove(&d);
}
