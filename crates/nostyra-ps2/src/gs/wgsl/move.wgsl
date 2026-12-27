// Copies a picture inside the memory, through a buffer beside it, as both may overlap.

struct Copy {
    from_base: u32, from_width: u32, from_format: u32, from_x: u32,
    from_y: u32, to_base: u32, to_width: u32, to_format: u32,
    to_x: u32, to_y: u32, width: u32, height: u32,
}

@group(0) @binding(0) var<uniform> job: Copy;
@group(0) @binding(1) var<storage, read_write> memory: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> between: array<u32>;

fn mask_of(format: u32) -> u32 {
    if (is_16(format)) { return 0xFFFFu; }
    switch (format) {
        case 0x01u, 0x31u: { return 0xFFFFFFu; }
        case 0x13u, 0x1Bu: { return 0xFFu; }
        case 0x14u, 0x24u, 0x2Cu: { return 0xFu; }
        default: { return 0xFFFFFFFFu; }
    }
}

@compute @workgroup_size(8, 8)
fn take(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= job.width || id.y >= job.height) { return; }
    let at = address(job.from_format, job.from_base, job.from_width,
        (job.from_x + id.x) & 2047u, (job.from_y + id.y) & 2047u);
    between[id.y * job.width + id.x] =
        (atomicLoad(&memory[at.x]) >> at.y) & mask_of(job.from_format);
}

@compute @workgroup_size(8, 8)
fn put(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= job.width || id.y >= job.height) { return; }
    let at = address(job.to_format, job.to_base, job.to_width,
        (job.to_x + id.x) & 2047u, (job.to_y + id.y) & 2047u);
    atomicAnd(&memory[at.x], ~(mask_of(job.to_format) << at.y));
    atomicOr(&memory[at.x], between[id.y * job.width + id.x] << at.y);
}
