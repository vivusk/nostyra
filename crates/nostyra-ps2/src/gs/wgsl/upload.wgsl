// Puts what programs sent into the memory: whole blocks, then single words.

struct Range { first: u32, count: u32, data: u32, spare: u32 }

@group(0) @binding(0) var<uniform> range: Range;
@group(0) @binding(1) var<storage, read_write> memory: array<atomic<u32>>;
// Block numbers and their words, or place, mask and value one after the other.
@group(0) @binding(2) var<storage, read> data: array<u32>;

@compute @workgroup_size(64)
fn blocks(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) i: u32) {
    let block = data[range.first + group.x];
    atomicStore(&memory[block * 64u + i], data[range.data + group.x * 64u + i]);
}

@compute @workgroup_size(64)
fn parts(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) i: u32) {
    let index = group.x * 64u + i;
    if (index >= range.count) {
        return;
    }
    let at = range.first + index * 3u;
    atomicAnd(&memory[data[at]], ~data[at + 1u]);
    atomicOr(&memory[data[at]], data[at + 2u]);
}
