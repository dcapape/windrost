/*
 * The sums that `amdgpu` does before changing the mode of a screen, with the code for the screens of a
 * Ryzen 6000 (DCN 3.1), and nothing behind: what it reads from the card is a zero, and its BIOS says as
 * little as possible. They are done in the thread of the check, with its stack and its SSE registers.
 */
#include "dm_services_types.h"
#include "dc.h"
#include "amdgpu.h"
#include "amdgpu_dm/amdgpu_dm.h"
#include "cgs_common.h"
#include "amdgpu_dm/dc_fpu.h"
#include "clk_mgr.h"
#include "core_types.h"
#include "dal_asic_id.h"
#include "dc_state.h"
#include "dc_state_priv.h"
#include "dc_plane.h"
#include "dc_stream.h"
#include "include/grph_object_ctrl_defs.h"
#include "program.h"

/* Where the driver leaves its questions to the other processor of the card, and where it reads that it is
   done. That one always is. */
#define ANSWERED 1

static u32 seen;

static u32
read_register(struct amdgpu_device *adev, u32 reg)
{
	seen++;
	return ANSWERED;
}

static void
write_register(struct amdgpu_device *adev, u32 reg, u32 value)
{
}

static uint8_t
no_connectors(struct dc_bios *bios)
{
	return 0;
}

static uint32_t
no_spectrum(struct dc_bios *bios, enum as_signal_type signal)
{
	return 0;
}

static enum bp_result
no_spectrum_info(struct dc_bios *bios, enum as_signal_type signal, uint32_t index,
    struct spread_spectrum_info *info)
{
	return BP_RESULT_NORECORD;
}

static const struct dc_vbios_funcs bios_functions = {
	.get_connectors_number = no_connectors,
	.get_ss_entry_number = no_spectrum,
	.get_spread_spectrum_info = no_spectrum_info,
};

/* The speeds that the firmware of the card would say: about those of one with LPDDR5-6400. */
static void
set_clocks(struct dc *dc)
{
	static const struct clk_limit_table_entry speeds[] = {
		{ .dcfclk_mhz = 400, .fclk_mhz = 400, .memclk_mhz = 400, .socclk_mhz = 400 },
		{ .dcfclk_mhz = 800, .fclk_mhz = 1000, .memclk_mhz = 1000, .socclk_mhz = 800 },
		{ .dcfclk_mhz = 1200, .fclk_mhz = 1600, .memclk_mhz = 1600, .socclk_mhz = 1200 },
	};
	struct clk_bw_params *all = dc->clk_mgr->bw_params;
	int i;

	for (i = 0; i < nitems(speeds); i++) {
		all->clk_table.entries[i] = speeds[i];
		all->clk_table.entries[i].dispclk_mhz = 1200;
		all->clk_table.entries[i].dppclk_mhz = 1200;
		all->clk_table.entries[i].wck_ratio = 2;
	}
	all->clk_table.num_entries = nitems(speeds);
	all->num_channels = 4;
	all->dram_channel_width_bytes = 4;
	dc->clk_mgr->dentist_vco_freq_khz = 3600000;
	DC_FP_START();
	dc->res_pool->funcs->update_bw_bounding_box(dc, all);
	DC_FP_END();
}

/* A mode with the blanks of CVT-RB, 60 times per second. */
static enum dc_status
try_mode(struct dc *dc, struct dc_sink *sink, int width, int height, int *clock)
{
	enum dc_status status = DC_ERROR_UNEXPECTED;
	struct dc_stream_state *stream = dc_create_stream_for_sink(sink);
	struct dc_plane_state *plane = dc_create_plane_state(dc);
	struct dc_state *state = dc_state_create(dc, NULL);
	struct dc_crtc_timing *timing;
	struct rect all = { 0, 0, width, height };

	if (stream == NULL || plane == NULL || state == NULL)
		goto out;
	timing = &stream->timing;
	timing->h_addressable = width;
	timing->h_front_porch = 48;
	timing->h_sync_width = 32;
	timing->h_total = width + 160;
	timing->v_addressable = height;
	timing->v_front_porch = 3;
	timing->v_sync_width = 6;
	timing->v_total = height + 60;
	timing->pix_clk_100hz = timing->h_total * timing->v_total * 60 / 100;
	timing->display_color_depth = COLOR_DEPTH_888;
	timing->pixel_encoding = PIXEL_ENCODING_RGB;
	stream->src = stream->dst = all;
	stream->output_color_space = COLOR_SPACE_SRGB;

	plane->src_rect = plane->dst_rect = plane->clip_rect = all;
	plane->plane_size.surface_size = plane->plane_size.chroma_size = all;
	plane->plane_size.surface_pitch = roundup(width, 256);
	plane->format = SURFACE_PIXEL_FORMAT_GRPH_ARGB8888;
	plane->tiling_info.gfx9.swizzle = DC_SW_LINEAR;

	status = dc_validate_stream(dc, stream);
	if (status == DC_OK)
		status = dc_validate_plane(dc, plane);
	if (status == DC_OK)
		status = dc_state_add_stream(dc, state, stream);
	if (status == DC_OK && !dc_state_add_plane(dc, stream, plane, state))
		status = DC_FAIL_ATTACH_SURFACES;
	if (status == DC_OK)
		status = dc_validate_global_state(dc, state, DC_VALIDATE_MODE_AND_PROGRAMMING);
	*clock = state->bw_ctx.bw.dcn.clk.dispclk_khz;
out:
	if (state != NULL)
		dc_state_release(state);
	if (plane != NULL)
		dc_plane_state_release(plane);
	if (stream != NULL)
		dc_stream_release(stream);
	return status;
}

int
check_modes(void)
{
	/* The last one is too much for the card. */
	static const struct { int width, height; bool fits; } modes[] = {
		{ 1024, 768, true }, { 1920, 1200, true }, { 2240, 1400, true }, { 2880, 1800, true },
		{ 15360, 8640, false },
	};
	struct amdgpu_device *adev = kvzalloc(sizeof(*adev), GFP_KERNEL);
	struct integrated_info *info = kzalloc(sizeof(*info), GFP_KERNEL);
	struct dc_bios *bios = kzalloc(sizeof(*bios), GFP_KERNEL);
	struct dc_init_data *init = kzalloc(sizeof(*init), GFP_KERNEL);
	struct dc_sink_init_data wanted = { .sink_signal = SIGNAL_TYPE_VIRTUAL };
	struct dc_sink *sink = NULL;
	struct dc *dc = NULL;
	int i, clock, failed = 1;

	if (adev == NULL || info == NULL || bios == NULL || init == NULL)
		goto out;
	adev->pdev = kzalloc(sizeof(*adev->pdev), GFP_KERNEL);
	if (adev->pdev == NULL)
		goto out;
	adev->pcie_rreg = read_register;
	adev->pcie_wreg = write_register;
	INIT_LIST_HEAD(&adev->dm.da_list);
	info->memory_type = LpDdr5MemType;
	info->ma_channel_number = 4;
	bios->funcs = &bios_functions;
	bios->integrated_info = info;
	bios->fw_info_valid = true;
	bios->fw_info.pll_info.crystal_frequency = 48000;

	init->asic_id.chip_family = FAMILY_YELLOW_CARP;
	init->asic_id.hw_internal_rev = YELLOW_CARP_B0 + 1;
	init->asic_id.chip_id = 0x1681;
	init->asic_id.vram_width = 128;
	init->driver = adev;
	init->cgs_device = amdgpu_cgs_create_device(adev);
	if (init->cgs_device == NULL)
		goto out;
	init->vbios_override = bios;
	init->dce_environment = DCE_ENV_PRODUCTION_DRV;
	init->num_virtual_links = 1;
	dc = dc_create(init);
	if (dc == NULL) {
		printf("driver: the part of the screens does not start\n");
		goto out;
	}
	set_clocks(dc);
	wanted.link = dc->links[dc->link_count - 1];
	sink = dc_sink_create(&wanted);
	if (sink == NULL)
		goto out;

	failed = 0;
	for (i = 0; i < nitems(modes); i++) {
		enum dc_status status = try_mode(dc, sink, modes[i].width, modes[i].height, &clock);

		printf("driver: %dx%d: %s, %d MHz\n", modes[i].width, modes[i].height,
		    dc_status_to_str(status), clock / 1000);
		failed |= (status == DC_OK) != modes[i].fits;
	}
	printf("driver: %u registers read\n", seen);
out:
	if (sink != NULL)
		dc_sink_release(sink);
	if (dc != NULL)
		dc_destroy(&dc);
	if (init != NULL && init->cgs_device != NULL)
		amdgpu_cgs_destroy_device(init->cgs_device);
	if (adev != NULL)
		kfree(adev->pdev);
	kvfree(adev);
	kfree(info);
	kfree(bios);
	kfree(init);
	return failed;
}
