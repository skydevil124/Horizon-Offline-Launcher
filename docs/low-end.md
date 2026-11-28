# Old hardware: DX10-era GPUs, integrated graphics, and computers with no GPU

What the game asks of the machine, what it can fall back to, and the settings it starts with
when the GPU is weak. The renderer's own fallback chain lives in `gfx::device_search`; the
settings profile lives in `horizon-client-render/src/low_end.rs`.

## What the graphics stack can reach

wgpu has no DirectX 10 or DirectX 11 backend. A machine only has to offer **one** of these:

| Path | Needs | Hardware it opens |
|---|---|---|
| `VULKAN` | a Vulkan 1.0 driver | 2016 and later GPUs (NVIDIA Kepler+, AMD GCN, Intel Skylake+) |
| `DX12` | DirectX 12, feature level 11_0 | DirectX 11-era GPUs and later; WARP (CPU) also answers here |
| `GL` | OpenGL 3.3 core or GLES 3.0 | DirectX 10-era GPUs: GeForce 8xxx+, Radeon HD 2xxx+, Intel HD Graphics; Mesa llvmpipe (CPU) |

So "DirectX 10 or later" in practice means **OpenGL 3.3**: a DX10-only GPU cannot use DX12
(feature level 10_0 is refused) and has no Vulkan driver, but its OpenGL driver does the job.
The order `Auto` tries is Vulkan → DX12 → OpenGL on Windows (`gfx::backend_order`), each backend
on a real GPU first, and last the chosen backends with a software adapter (WARP, llvmpipe,
SwiftShader) allowed, so a machine with no usable driver still shows a frame instead of an error.

Known hardware the renderer already special-cases: Mesa `hasvk` on Haswell (vertex corruption,
skipped for OpenGL), non-conformant adapters that wgpu hides (Ivy Bridge's hasvk), and Intel HD
2500/Fermi-class GPUs that only have OpenGL.

### With no driver at all

Windows: download [Mesa for Windows](https://github.com/pal1000/mesa-dist-win/releases)
(llvmpipe, opengl32.dll for x64), and copy `opengl32.dll` beside `horizon-client.exe` (or into
the folder the launcher starts it from). Set `HORIZON_GRAPHICS_API=opengl` so the GL backend is
tried first. Expect 5–25 frames per second at the low-end settings below; a CPU rasterizer
scales with cores and memory bandwidth, not with the GPU.

Linux: `libgl1-mesa-dri` provides `swrast`/`llvmpipe`; `LIBGL_ALWAYS_SOFTWARE=1` forces it.

### Choosing the backend by hand

`HORIZON_GRAPHICS_API` (or Video Settings → Graphics API, Windows): `auto`, `vulkan`, `dx12`,
`opengl`. `opengl` is the one to try when a newer backend crashes in a driver.

## The low-end profile

`low_end::apply` runs before the first world when

- `HORIZON_LOW_END` is set to `1`, `true`, `yes` or `on` (or set empty), or
- it is the **first run** (`options.txt` does not exist yet) and the adapter is integrated
  graphics or a software rasterizer.

`HORIZON_LOW_END=0` turns the automatic choice off, so a returning player on old hardware keeps
exactly their saved settings. The profile is a starting point: every value is a normal option,
and changing any of them saves the player's own settings as `custom`.

It sets Performance's values (8 chunks, 6 simulation chunks, clouds off, no entity shadows, 2/3
particles, mipmaps off, biome blend off, weather radius 3) and then, for shared-memory and
CPU-drawn frames:

| Setting | Value | Why |
|---|---|---|
| Render distance | 6 chunks (never above what the player set) | mesh building and draw calls dominate a weak CPU |
| Simulation distance | 5 chunks | fewer mobs, ticks and entity tracking |
| Resolution scale | 70 % | fill rate is what an iGPU or llvmpipe pays for; the HUD stays native |
| Far detail | Reduced | a silhouette beyond the loaded chunks instead of full detail |
| LOD distance | 128 blocks at most | far terrain is cheap but not free |
| Frame generation, GPU culling | off | both need headroom that does not exist here |
| Shadow cache | on | reuse the last shadow map while sun and view match |
| Section uploads | 4 per frame, 4 MiB | bursts of section uploads stall the frame the player sees |
| Texture budget | 256 MiB at most | iGPUs draw from system memory |
| Chunk workers | Auto (`horizon_threads::default_workers`) | every core but one; `HORIZON_WORKER_THREADS=N` caps it |

## Multithreading

The game is already multi-threaded the way a voxel game has to be, and the pool sizes adapt to
the machine:

- **Chunk workers** (`streaming.rs`): generation, lighting and meshing on
  `horizon_threads::default_workers()` threads — every core but one, and on Apple silicon only
  the performance cores (`horizon_threads::workers_for`).
- **Server thread** (`game/integrated.rs`): the world ticks on its own thread, at raised
  priority, while the window only draws the snapshots it is sent.
- **Audio, network, file saving** each own a thread.

On a 2-core machine that is one chunk worker; `HORIZON_WORKER_THREADS` overrides the count for
every pool (e.g. `2` on a 4-core laptop that needs a core for the desktop).

## What this does not do

- DirectX 10 cannot be used directly: no GPU driver API for it exists in wgpu, and emulating it
  would be a new renderer. The OpenGL backend is the supported answer.
- A CPU rasterizer will not reach 60 fps; the profile makes it usable, not fast. Bedrock's
  "no GPU" path is a different renderer with a much lower feature ceiling.
- Shader packs, HDR, TAA and frame generation stay off: they assume a real GPU.
