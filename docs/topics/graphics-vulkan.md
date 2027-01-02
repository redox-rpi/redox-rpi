# Vulkan on the Pi 400 (Mesa v3dv)

Part of [graphics](graphics.md). Plan for
[#1548](https://github.com/redox-rpi/redox-rpi/issues/1548): Vulkan on the
Pi 400's V3D 4.2 through Mesa's `v3dv` driver, on top of the same daemon
(`v3dd`, [redox-rpi/vc4d](https://github.com/redox-rpi/vc4d)) and Mesa
branch (`redox-24.0`, experiment `mesa-v3d`) that give OpenGL ES 3.0 today.
On Linux, v3dv gives Vulkan 1.2 on the Pi 4 (1.3 in newer Mesa).

The plan comes from v3dd at vc4d `701ad86` and Mesa `a88108f67`
(`src/broadcom/vulkan`). Sizes: S a few days, M one to two weeks, L more.

## What v3dv asks of the kernel

v3dv opens the render node `/dev/dri/renderD128` (v3dd) and, if there is
one, the primary node of the display device (`brcm,bcm2711-vc5`, vc4d) for
WSI buffers. It does not depend on a display device.

| Feature | v3dv | v3dd today |
|---|---|---|
| `GET_PARAM` `SUPPORTS_TFU`, `SUPPORTS_CSD`, `SUPPORTS_CACHE_FLUSH` | **required**: without all three no device is listed (`device_has_expected_features()`) | CSD yes; TFU no; cache flush is honoured (v3dd flushes around every job) but the parameter is not answered |
| `SUBMIT_TFU` (texture formatting unit: raster to tiled, mipmaps) | required (the parameter above) | missing |
| `SUBMIT_CL`, `SUBMIT_CSD`, `CREATE_BO`, `MMAP_BO`, `GET_BO_OFFSET`, `WAIT_BO`, `GEM_CLOSE` | used | yes |
| render job without a bin job (`bcl_start == bcl_end`) | used for render passes with no draws (clears, copies) | refused |
| `SUPPORTS_MULTISYNC_EXT` (`DRM_V3D_EXT_ID_MULTI_SYNC`: several in/out syncobjs and a wait stage per job) | optional; without it v3dv's single-sync path merges fences through **sync files** | missing; `extensions != 0` is refused |
| DRM syncobjs: create, destroy, wait, reset, signal | used (Vulkan runtime) | yes |
| syncobj timelines (`DRM_CAP_SYNCOBJ_TIMELINE`) | optional; the runtime emulates timelines on binary syncobjs | cap answers 0 |
| sync files (`SYNCOBJ_HANDLE_TO_FD` / `FD_TO_HANDLE` with the sync-file flags) | single-sync path, performance queries, external semaphores | missing; Redox has no sync files |
| `SUPPORTS_CPU_QUEUE` (`SUBMIT_CPU`: timestamp and indirect-CSD jobs in the kernel) | optional; without it v3dv does these jobs on the CPU | missing |
| `SUPPORTS_PERFMON` (`PERFMON_*`) | optional: `VK_KHR_performance_query` | missing |
| BO size | `vkAllocateMemory` allocations of tens of MiB are normal | 16 MiB at most, physically contiguous |

relibc carries the V3D ioctls through experiment `v3d-ioctl` (`relibc/0024`,
`0025`): `SUBMIT_CL`, `SUBMIT_CSD`, the BO calls, the syncobj calls above,
the PRIME and dumb-buffer calls. It has no `SUBMIT_TFU`, `SUBMIT_CPU`,
`PERFMON_*` and no sync-file calls, and it does not pass a submit's
`extensions` chain (a pointer to `drm_v3d_multi_sync`, which points to two
syncobj arrays).

**Choice: multisync, no sync files.** With multisync, v3dv needs sync files
only for performance queries and external semaphores, which can wait.
Multisync is a v3dd and relibc change; sync files would be a new kernel
object on Redox.

## Mesa and user space

- **Driver:** `-Dvulkan-drivers=broadcom` in the `mesa-v3d` recipe gives
  `libvulkan_broadcom.so` and its ICD file. No LLVM and no glslang: v3dv
  compiles SPIR-V through NIR, and its internal shaders are built with the
  NIR builder.
- **WSI:** Mesa builds the headless WSI (`VK_EXT_headless_surface`)
  everywhere but Windows, so off-screen swapchains work without a window
  system. On-screen output needs a Redox WSI (below).
- **Loader:** the Khronos Vulkan-Loader (CMake), new recipe. It finds the
  ICD through `/usr/share/vulkan/icd.d/broadcom_icd.aarch64.json`.
- **Tools:** `vulkaninfo` (Vulkan-Tools), a small `vk-probe` in `tools/`
  (clear, triangle, compute, read back, hash; the Vulkan twin of
  `gles-probe`), and later dEQP-VK from VK-GL-CTS (the same package as
  dEQP-GLES in [#1549](https://github.com/redox-rpi/redox-rpi/issues/1549)).
  Mesa's CI keeps the expected v3dv results on the Pi 4 under
  `src/broadcom/ci/`.

## Steps

Each step ends with a test on the lab Pi 400 (pi-tests row, network boot);
QEMU has no V3D and only checks that the programs start.

| Step | What | Size | Pi proof |
|---|---|---|---|
| 1 | **Build.** Experiment `mesa-v3dv` (needs `mesa-v3d`): v3dv, the loader, `vulkaninfo`. No kernel change. | S | `vulkaninfo` runs and lists no device, and v3dv logs which kernel feature is missing (TFU). OpenGL ES unchanged: `gles-probe`, `wgpu-probe`. |
| 2 | **TFU and cache flush.** v3dd: `SUBMIT_TFU` (Linux `v3d_tfu_job_run()`, the TFU registers and its interrupt), `SUPPORTS_TFU` and `SUPPORTS_CACHE_FLUSH` answer 1. relibc: `SUBMIT_TFU`. Mesa's GL driver uses the TFU too, for mipmaps and blits. | M | A TFU job converts a raster image to UIF and back, compared with a CPU reference (a `v3dprobe` case). `gles-probe` and a mipmapped texture through Mesa GL unchanged. |
| 3 | **Jobs v3dv sends.** Render job without a bin job. Multisync: relibc passes the `extensions` chain, v3dd reads `drm_v3d_multi_sync`, waits on all in-syncs (queue order covers most), signals every out-sync. `SUPPORTS_MULTISYNC_EXT` answers 1. | M | `vulkaninfo` lists `V3D 4.2`. `vk-probe`: clear, triangle and a compute shader right, hash stable over 100 runs; no v3dd reset. |
| 4 | **Memory.** BOs beyond 16 MiB from scattered pages: v3dd already maps scattered pages for imported buffers; CPU mappings stay one fmap per BO. | S–M | `vk-probe` allocates and fills 64 and 128 MiB images; `vulkaninfo` heap size. |
| 5 | **Conformance.** dEQP-VK, headless, in groups: `api`, `memory`, `compute`, `renderpass`, `synchronization` (binary and emulated timeline), `texture`. Results compared with Mesa CI's Pi 4 lists; each difference gets an issue. | L | A pi-tests row per group with the results file and the comparison. |
| 6 | **On screen.** A Redox WSI in Mesa: a swapchain whose present copies the image into an Orbital window, as Mesa's `redox` EGL platform does for OpenGL ES. Later without the copy, through PRIME into vc4d's buffer, as `orbital-gl` does. | M, then L | `vkcube` in an Orbital window, watched by a person; frame time logged. |

Not planned now: performance queries (`PERFMON_*`, sync files),
`SUBMIT_CPU` (v3dv's CPU fallback covers it), external semaphores and
memory between processes, Vulkan on the Pi 3 family (V3D 2.1 has no Vulkan
driver), and the Pi 5 (V3D 7.1).

## Size and order

Steps 1 to 4 give a working off-screen Vulkan device: about M+M+M+S, four to
six weeks of one session. Step 5 is open-ended (L); step 6 can start after
step 3. Steps 2 and 4 also help OpenGL ES (TFU blits, larger textures), so
they are worth doing even if Vulkan stops after step 3.

**Risks**

- **TFU.** It has no public documentation beyond Linux `v3d_tfu_job_run()`
  and Mesa's TFU packets. A wrong setup can hang the bus; v3dd arms the SoC
  watchdog around jobs.
- **Allocation pattern.** v3dv allocates and frees many small BOs. v3dd
  serves BOs in a single-threaded request loop, and every BO is a scheme
  call.
- **Job queue.** dEQP-VK synchronization tests rely on fences signalled in
  order across the CL and CSD queues. v3dd runs one queue for both, which
  is stricter than Linux and should pass, but may be slower.
- **Mesa age.** The branch is Mesa 24.0; v3dv fixes since then come with a
  Mesa update, which is separate work.
