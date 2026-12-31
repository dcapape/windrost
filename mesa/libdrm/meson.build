# The libdrm of RADV in windrost: its part for `amdgpu` is that of the original, and what talks to the
# system is in `xf86drm_mios.c`.
project('libdrm', 'c', version : '2.4.133', default_options : ['c_std=c11'])

inc = include_directories('mios', '.', 'include/drm', 'amdgpu')

libdrm_amdgpu = static_library(
  'drm_amdgpu',
  'mios/xf86drm_mios.c',
  'amdgpu/amdgpu_bo.c', 'amdgpu/amdgpu_cs.c', 'amdgpu/amdgpu_device.c',
  'amdgpu/amdgpu_gpu_info.c', 'amdgpu/amdgpu_vamgr.c', 'amdgpu/handle_table.c',
  c_args : [
    '-DHAVE_LIBDRM_ATOMIC_PRIMITIVES=1', '-DHAVE_VISIBILITY=0', '-D_GNU_SOURCE',
    '-DAMDGPU_ASIC_ID_TABLE="amdgpu.ids"', '-include', 'mios_unix.h',
  ],
  include_directories : inc,
  dependencies : dependency('threads'),
)

dep = declare_dependency(
  link_with : libdrm_amdgpu,
  include_directories : inc,
  compile_args : ['-include', 'mios_unix.h'],
  dependencies : dependency('threads'),
  version : meson.project_version(),
)
meson.override_dependency('libdrm', dep)
meson.override_dependency('libdrm_amdgpu', dep)
