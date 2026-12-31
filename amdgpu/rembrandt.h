/*
 * What `amdgpu` says of the graphics card of a Ryzen 6000. It is an entry of
 * src/amd/common/amdgpu_devices.c, of Mesa:
 *
 * Copyright 2023 Google LLC
 * SPDX-License-Identifier: MIT
 */
static const struct {
	struct drm_amdgpu_info_hw_ip hw_ip_gfx, hw_ip_compute;
	struct drm_amdgpu_info_firmware fw_gfx_me, fw_gfx_pfp, fw_gfx_mec;
	uint32_t mmr_regs[3];
	uint32_t mmr_reg_count;
	struct drm_amdgpu_info_device dev;
	struct drm_amdgpu_memory_info mem;
} rembrandt = {
	.hw_ip_gfx = {
		.hw_ip_version_major = 10,
		.hw_ip_version_minor = 0,
		.capabilities_flags = 0ULL,
		.ib_start_alignment = 32,
		.ib_size_alignment = 32,
		.available_rings = 0x1,
		.ip_discovery_version = 0xa0303,
	},
	.hw_ip_compute = {
		.hw_ip_version_major = 10,
		.hw_ip_version_minor = 0,
		.capabilities_flags = 0ULL,
		.ib_start_alignment = 32,
		.ib_size_alignment = 32,
		.available_rings = 0xf,
		.ip_discovery_version = 0xa0303,
	},
	.fw_gfx_me = {
		.ver = 64,
		.feature = 44,
	},
	.fw_gfx_pfp = {
		.ver = 104,
		.feature = 44,
	},
	.fw_gfx_mec = {
		.ver = 122,
		.feature = 44,
	},
	.mmr_regs = {
		0x263e, 0xffffffff, 0x00000242,
	},
	.mmr_reg_count = 1,
	.dev = {
		.device_id = 0x1681,
		.chip_rev = 0x02,
		.external_rev = 0x20,
		.pci_rev = 0xc3,
		.family = AMDGPU_FAMILY_YC,
		.num_shader_engines = 1,
		.num_shader_arrays_per_engine = 2,
		.gpu_counter_freq = 100000,
		.max_engine_clock = 2200000ULL,
		.max_memory_clock = 800000ULL,
		.cu_active_number = 12,
		.cu_ao_mask = 0x3f3f,
		.cu_bitmap = {
			{ 0x3f, 0x3f, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
		},
		.enabled_rb_pipes_mask = 0xf,
		.num_rb_pipes = 4,
		.num_hw_gfx_contexts = 8,
		.pcie_gen = 4,
		.ids_flags = 0x11ULL,
		.virtual_address_offset = 0x10000ULL,
		.virtual_address_max = 0x800000000000ULL,
		.virtual_address_alignment = 4096,
		.pte_fragment_size = 2097152,
		.gart_page_size = 4096,
		.ce_ram_size = 65536,
		.vram_type = 12,
		.vram_bit_width = 128,
		.vce_harvest_config = 0,
		.gc_double_offchip_lds_buf = 1,
		.prim_buf_gpu_addr = 0ULL,
		.pos_buf_gpu_addr = 0ULL,
		.cntl_sb_buf_gpu_addr = 0ULL,
		.param_buf_gpu_addr = 0ULL,
		.prim_buf_size = 0,
		.pos_buf_size = 0,
		.cntl_sb_buf_size = 0,
		.param_buf_size = 0,
		.wave_front_size = 32,
		.num_shader_visible_vgprs = 1024,
		.num_cu_per_sh = 6,
		.num_tcc_blocks = 4,
		.gs_vgt_table_depth = 32,
		.gs_prim_buffer_depth = 1792,
		.max_gs_waves_per_vgt = 32,
		.pcie_num_lanes = 16,
		.cu_ao_bitmap = {
			{ 0x3f, 0x3f, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
			{ 0x0, 0x0, 0x0, 0x0, },
		},
		.high_va_offset = 0xffff800000000000ULL,
		.high_va_max = 0xffffffffffbfe000ULL,
		.pa_sc_tile_steering_override = 0,
		.tcc_disabled_mask = 0ULL,
		.min_engine_clock = 200000ULL,
		.min_memory_clock = 400000ULL,
		.tcp_cache_size = 0,
		.num_sqc_per_wgp = 0,
		.sqc_data_cache_size = 0,
		.sqc_inst_cache_size = 0,
		.gl1c_cache_size = 0,
		.gl2c_cache_size = 0,
		.mall_size = 0ULL,
		.enabled_rb_pipes_mask_hi = 0,
	},
	.mem = {
		.vram = {
			.total_heap_size = 536870912ULL,
			.usable_heap_size = 502964224ULL,
			.heap_usage = 335503360ULL,
			.max_allocation = 377223168ULL,
		},
		.cpu_accessible_vram = {
			.total_heap_size = 536870912ULL,
			.usable_heap_size = 502964224ULL,
			.heap_usage = 335503360ULL,
			.max_allocation = 377223168ULL,
		},
		.gtt = {
			.total_heap_size = 8589934592ULL,
			.usable_heap_size = 8565764096ULL,
			.heap_usage = 281124864ULL,
			.max_allocation = 6424323072ULL,
		},
	},
};
