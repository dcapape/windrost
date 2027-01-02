//! What `msi.dll` exports, with the numbers of Windows, by which some look them up. Each function that
//! takes texts has two: with those of the code page (`A`) and with the wide ones (`W`). Here it is
//! written once, and `L` is what the letters are.

use crate::databases::*;
use crate::files::*;
use crate::handles::*;
use crate::patches::*;
use crate::preview::*;
use crate::products::*;
use crate::records::*;
use crate::run::*;
use crate::session::*;
use crate::sources::*;
use crate::summaries::*;
use crate::ui::*;

/// Exports a function with its number, and with the name of Windows.
macro_rules! export {
    ($name:expr, $number:literal, $function:path) => {
        core::arch::global_asm!(
            concat!(".globl numbered_", $name),
            concat!("numbered_", $name, ": jmp {}"),
            ".section .drectve,\"yn\"",
            concat!(
                ".ascii \" -export:", $name, "=numbered_", $name, ",@", $number, "\""
            ),
            ".text",
            sym $function,
        );
    };
}

macro_rules! pairs {
    ($($narrow:literal $wide:literal $name:ident = $function:ident
        ($($given:ident: $kind:ty),*) -> $answer:ty;)*) => {
        mod narrow {
            use super::*;
            type L = u8;
            $(pub unsafe extern "system" fn $name($($given: $kind),*) -> $answer {
                // SAFETY: what it is given has to be valid, as on Windows.
                unsafe { $function::<L>($($given),*) }
            }
            export!(concat!(stringify!($name), "A"), $narrow, $name);)*
        }
        mod wide {
            use super::*;
            type L = u16;
            $(pub unsafe extern "system" fn $name($($given: $kind),*) -> $answer {
                // SAFETY: the same.
                unsafe { $function::<L>($($given),*) }
            }
            export!(concat!(stringify!($name), "W"), $wide, $name);)*
        }
    };
}

macro_rules! alone {
    ($($number:literal $name:ident = $function:ident
        ($($given:ident: $kind:ty),*) -> $answer:ty;)*) => {
        $(unsafe extern "system" fn $name($($given: $kind),*) -> $answer {
            // SAFETY: what it is given has to be valid, as on Windows.
            unsafe { $function($($given),*) }
        }
        export!(stringify!($name), $number, $name);)*
    };
}

comun::numbers_above!(1000);

pairs! {
    5 6 MsiAdvertiseProduct = advertise_product(a: *const L, b: *const L, c: *const L, d: u16) -> u32;
    9 10 MsiCollectUserInfo = collect_user_info(a: *const L) -> u32;
    11 14 MsiConfigureFeature = configure_feature(a: *const L, b: *const L, c: i32) -> u32;
    15 16 MsiConfigureProduct = configure_product(a: *const L, b: i32, c: i32) -> u32;
    18 19 MsiDatabaseApplyTransform = database_apply_transform(a: u32, b: *const L, c: i32) -> u32;
    21 22 MsiDatabaseExport = database_export(a: u32, b: *const L, c: *const L, d: *const L) -> u32;
    23 24 MsiDatabaseGenerateTransform = database_generate_transform(a: u32, b: u32, c: *const L, d: i32, e: i32) -> u32;
    25 26 MsiDatabaseGetPrimaryKeys = database_get_primary_keys(a: u32, b: *const L, c: *mut u32) -> u32;
    27 28 MsiDatabaseImport = database_import(a: u32, b: *const L, c: *const L) -> u32;
    29 30 MsiDatabaseMerge = database_merge(a: u32, b: u32, c: *const L) -> u32;
    31 32 MsiDatabaseOpenView = database_open_view(a: u32, b: *const L, c: *mut u32) -> u32;
    33 34 MsiDoAction = do_action(a: u32, b: *const L) -> u32;
    36 37 MsiEnumClients = enum_clients(a: *const L, b: u32, c: *mut L) -> u32;
    38 39 MsiEnumComponentQualifiers = enum_component_qualifiers(a: *const L, b: u32, c: *mut L, d: *mut u32, e: *mut L, f: *mut u32) -> u32;
    40 41 MsiEnumComponents = enum_components(a: u32, b: *mut L) -> u32;
    42 43 MsiEnumFeatures = enum_features(a: *const L, b: u32, c: *mut L, d: *mut L) -> u32;
    44 45 MsiEnumProducts = enum_products(a: u32, b: *mut L) -> u32;
    46 47 MsiEvaluateCondition = evaluate_condition(a: u32, b: *const L) -> i32;
    50 51 MsiGetComponentState = get_component_state(a: u32, b: *const L, c: *mut i32, d: *mut i32) -> u32;
    53 54 MsiGetFeatureCost = get_feature_cost(a: u32, b: *const L, c: i32, d: i32, e: *mut i32) -> u32;
    55 56 MsiGetFeatureInfo = get_feature_info(a: u32, b: *const L, c: *mut u32, d: *mut L, e: *mut u32, f: *mut L, g: *mut u32) -> u32;
    57 58 MsiGetFeatureState = get_feature_state(a: u32, b: *const L, c: *mut i32, d: *mut i32) -> u32;
    59 60 MsiGetFeatureUsage = get_feature_usage(a: *const L, b: *const L, c: *mut u32, d: *mut u16) -> u32;
    61 62 MsiGetFeatureValidStates = get_feature_valid_states(a: u32, b: *const L, c: *mut u32) -> u32;
    65 66 MsiGetProductCode = get_product_code(a: *const L, b: *mut L) -> u32;
    67 70 MsiGetProductInfo = get_product_info(a: *const L, b: *const L, c: *mut L, d: *mut u32) -> u32;
    68 69 MsiGetProductInfoFromScript = get_product_info_from_script(a: *const L, b: *mut L, c: *mut u16, d: *mut u32, e: *mut L, f: *mut u32, g: *mut L, h: *mut u32) -> u32;
    71 72 MsiGetProductProperty = get_product_property(a: u32, b: *const L, c: *mut L, d: *mut u32) -> u32;
    73 74 MsiGetProperty = get_property(a: u32, b: *const L, c: *mut L, d: *mut u32) -> u32;
    75 76 MsiGetSourcePath = get_source_path(a: u32, b: *const L, c: *mut L, d: *mut u32) -> u32;
    77 78 MsiGetSummaryInformation = get_summary_information(a: u32, b: *const L, c: u32, d: *mut u32) -> u32;
    79 80 MsiGetTargetPath = get_target_path(a: u32, b: *const L, c: *mut L, d: *mut u32) -> u32;
    81 82 MsiGetUserInfo = get_user_info(a: *const L, b: *mut L, c: *mut u32, d: *mut L, e: *mut u32, f: *mut L, g: *mut u32) -> i32;
    83 84 MsiInstallMissingComponent = install_missing_component(a: *const L, b: *const L, c: i32) -> u32;
    85 86 MsiInstallMissingFile = install_missing_file(a: *const L, b: *const L) -> u32;
    87 88 MsiInstallProduct = install_product(a: *const L, b: *const L) -> u32;
    89 90 MsiLocateComponent = locate_component(a: *const L, b: *mut L, c: *mut u32) -> i32;
    91 92 MsiOpenDatabase = open_database(a: *const L, b: *const L, c: *mut u32) -> u32;
    93 94 MsiOpenPackage = open_package(a: *const L, b: *mut u32) -> u32;
    95 96 MsiOpenProduct = open_product(a: *const L, b: *mut u32) -> u32;
    97 98 MsiPreviewBillboard = preview_billboard(a: u32, b: *const L, c: *const L) -> u32;
    99 100 MsiPreviewDialog = preview_dialog(a: u32, b: *const L) -> u32;
    101 102 MsiProcessAdvertiseScript = process_advertise_script(a: *const L, b: *const L, c: usize, d: i32, e: i32) -> u32;
    104 107 MsiProvideComponent = provide_component(a: *const L, b: *const L, c: *const L, d: u32, e: *mut L, f: *mut u32) -> u32;
    108 109 MsiProvideQualifiedComponent = provide_qualified_component(a: *const L, b: *const L, c: u32, d: *mut L, e: *mut u32) -> u32;
    110 111 MsiQueryFeatureState = query_feature_state(a: *const L, b: *const L) -> i32;
    112 113 MsiQueryProductState = query_product_state(a: *const L) -> i32;
    117 118 MsiRecordGetString = record_get_string(a: u32, b: u32, c: *mut L, d: *mut u32) -> u32;
    122 123 MsiRecordSetStream = record_set_stream(a: u32, b: u32, c: *const L) -> u32;
    124 125 MsiRecordSetString = record_set_string(a: u32, b: u32, c: *const L) -> u32;
    126 129 MsiReinstallFeature = reinstall_feature(a: *const L, b: *const L, c: u32) -> u32;
    130 131 MsiReinstallProduct = reinstall_product(a: *const L, b: u32) -> u32;
    132 133 MsiSequence = sequence(a: u32, b: *const L, c: i32) -> u32;
    134 135 MsiSetComponentState = set_component_state(a: u32, b: *const L, c: i32) -> u32;
    136 137 MsiSetExternalUI = set_external_ui(a: Option<Handler<L>>, b: u32, c: usize) -> Option<Handler<L>>;
    138 139 MsiSetFeatureState = set_feature_state(a: u32, b: *const L, c: i32) -> u32;
    144 145 MsiSetProperty = set_property(a: u32, b: *const L, c: *const L) -> u32;
    146 147 MsiSetTargetPath = set_target_path(a: u32, b: *const L, c: *const L) -> u32;
    148 150 MsiSummaryInfoGetProperty = summary_info_get_property(a: u32, b: u32, c: *mut u32, d: *mut i32, e: *mut [u32; 2], f: *mut L, g: *mut u32) -> u32;
    152 153 MsiSummaryInfoSetProperty = summary_info_set_property(a: u32, b: u32, c: u32, d: i32, e: *mut [u32; 2], f: *const L) -> u32;
    154 155 MsiUseFeature = use_feature(a: *const L, b: *const L) -> i32;
    156 157 MsiVerifyPackage = verify_package(a: *const L) -> u32;
    161 162 MsiViewGetError = view_get_error(a: u32, b: *mut L, c: *mut u32) -> i32;
    164 165 MsiDatabaseIsTablePersistent = database_is_table_persistent(a: u32, b: *const L) -> i32;
    168 169 MsiEnableLog = enable_log(a: u32, b: *const L, c: u32) -> u32;
    170 171 MsiFormatRecord = format_record(a: u32, b: u32, c: *mut L, d: *mut u32) -> u32;
    172 173 MsiGetComponentPath = get_component_path(a: *const L, b: *const L, c: *mut L, d: *mut u32) -> i32;
    174 175 MsiApplyPatch = apply_patch(a: *const L, b: *const L, c: i32, d: *const L) -> u32;
    176 177 MsiAdvertiseScript = advertise_script(a: *const L, b: u32, c: *const usize, d: i32) -> u32;
    178 179 MsiGetPatchInfo = get_patch_info(a: *const L, b: *const L, c: *mut L, d: *mut u32) -> u32;
    180 181 MsiEnumPatches = enum_patches(a: *const L, b: u32, c: *mut L, d: *mut L, e: *mut u32) -> u32;
    185 186 MsiCreateTransformSummaryInfo = create_transform_summary_info(a: u32, b: u32, c: *const L, d: i32, e: i32) -> u32;
    189 190 MsiConfigureProductEx = configure_product_ex(a: *const L, b: i32, c: i32, d: *const L) -> u32;
    192 193 MsiUseFeatureEx = use_feature_ex(a: *const L, b: *const L, c: u32, d: u32) -> i32;
    194 195 MsiGetFileVersion = get_file_version(a: *const L, b: *mut L, c: *mut u32, d: *mut L, e: *mut u32) -> u32;
    202 203 MsiProvideQualifiedComponentEx = provide_qualified_component_ex(a: *const L, b: *const L, c: u32, d: *const L, e: u32, f: u32, g: *mut L, h: *mut u32) -> u32;
    204 205 MsiEnumRelatedProducts = enum_related_products(a: *const L, b: u32, c: u32, d: *mut L) -> u32;
    206 207 MsiSetFeatureAttributes = set_feature_attributes(a: u32, b: *const L, c: u32) -> u32;
    208 209 MsiSourceListClearAll = source_list_clear_all(a: *const L, b: *const L, c: u32) -> u32;
    210 211 MsiSourceListAddSource = source_list_add_source(a: *const L, b: *const L, c: u32, d: *const L) -> u32;
    212 213 MsiSourceListForceResolution = source_list_force_resolution(a: *const L, b: *const L, c: u32) -> u32;
    214 215 MsiIsProductElevated = is_product_elevated(a: *const L, b: *mut i32) -> u32;
    216 217 MsiGetShortcutTarget = get_shortcut_target(a: *const L, b: *mut L, c: *mut L, d: *mut L) -> u32;
    218 219 MsiGetFileHash = get_file_hash(a: *const L, b: u32, c: *mut FileHash) -> u32;
    220 221 MsiEnumComponentCosts = enum_component_costs(a: u32, b: *const L, c: u32, d: i32, e: *mut L, f: *mut u32, g: *mut i32, h: *mut i32) -> u32;
    223 224 MsiGetFileSignatureInformation = get_file_signature_information(a: *const L, b: u32, c: *mut usize, d: *mut u8, e: *mut u32) -> i32;
    225 226 MsiProvideAssembly = provide_assembly(a: *const L, b: *const L, c: u32, d: i32, e: *mut L, f: *mut u32) -> u32;
    227 228 MsiAdvertiseProductEx = advertise_product_ex(a: *const L, b: *const L, c: *const L, d: u16, e: u32, f: u32) -> u32;
    229 230 MsiNotifySidChange = notify_sid_change(a: *const L, b: *const L) -> u32;
    231 232 MsiOpenPackageEx = open_package_ex(a: *const L, b: u32, c: *mut u32) -> u32;
    237 238 MsiRemovePatches = remove_patches(a: *const L, b: *const L, c: i32, d: *const L) -> u32;
    239 240 MsiApplyMultiplePatches = apply_multiple_patches(a: *const L, b: *const L, c: *const L) -> u32;
    241 242 MsiExtractPatchXMLData = extract_patch_xml_data(a: *const L, b: u32, c: *mut L, d: *mut u32) -> u32;
    243 244 MsiGetPatchInfoEx = get_patch_info_ex(a: *const L, b: *const L, c: *const L, d: i32, e: *const L, f: *mut L, g: *mut u32) -> u32;
    245 246 MsiEnumProductsEx = enum_products_ex(a: *const L, b: *const L, c: u32, d: u32, e: *mut L, f: *mut i32, g: *mut L, h: *mut u32) -> u32;
    247 248 MsiGetProductInfoEx = get_product_info_ex(a: *const L, b: *const L, c: i32, d: *const L, e: *mut L, f: *mut u32) -> u32;
    249 250 MsiQueryComponentState = query_component_state(a: *const L, b: *const L, c: i32, d: *const L, e: *mut i32) -> u32;
    251 252 MsiQueryFeatureStateEx = query_feature_state_ex(a: *const L, b: *const L, c: i32, d: *const L, e: *mut i32) -> u32;
    253 254 MsiDeterminePatchSequence = determine_patch_sequence(a: *const L, b: *const L, c: i32, d: u32, e: *mut PatchInfo<L>) -> u32;
    255 256 MsiSourceListAddSourceEx = source_list_add_source_ex(a: *const L, b: *const L, c: i32, d: u32, e: *const L, f: u32) -> u32;
    257 258 MsiSourceListClearSource = source_list_clear_source(a: *const L, b: *const L, c: i32, d: u32, e: *const L) -> u32;
    259 260 MsiSourceListClearAllEx = source_list_clear_all_ex(a: *const L, b: *const L, c: i32, d: u32) -> u32;
    261 262 MsiSourceListForceResolutionEx = source_list_force_resolution_ex(a: *const L, b: *const L, c: i32, d: u32) -> u32;
    263 264 MsiSourceListEnumSources = source_list_enum_sources(a: *const L, b: *const L, c: i32, d: u32, e: u32, f: *mut L, g: *mut u32) -> u32;
    265 266 MsiSourceListGetInfo = source_list_get_info(a: *const L, b: *const L, c: i32, d: u32, e: *const L, f: *mut L, g: *mut u32) -> u32;
    267 268 MsiSourceListSetInfo = source_list_set_info(a: *const L, b: *const L, c: i32, d: u32, e: *const L, f: *const L) -> u32;
    269 270 MsiEnumPatchesEx = enum_patches_ex(a: *const L, b: *const L, c: u32, d: u32, e: u32, f: *mut L, g: *mut L, h: *mut i32, i: *mut L, j: *mut u32) -> u32;
    271 272 MsiSourceListEnumMediaDisks = source_list_enum_media_disks(a: *const L, b: *const L, c: i32, d: u32, e: u32, f: *mut u32, g: *mut L, h: *mut u32, i: *mut L, j: *mut u32) -> u32;
    273 274 MsiSourceListAddMediaDisk = source_list_add_media_disk(a: *const L, b: *const L, c: i32, d: u32, e: u32, f: *const L, g: *const L) -> u32;
    275 276 MsiSourceListClearMediaDisk = source_list_clear_media_disk(a: *const L, b: *const L, c: i32, d: u32, e: u32) -> u32;
    277 278 MsiDetermineApplicablePatches = determine_applicable_patches(a: *const L, b: u32, c: *mut PatchInfo<L>) -> u32;
    282 283 MsiGetPatchFileList = get_patch_file_list(a: *const L, b: *const L, c: *mut u32, d: *mut *mut u32) -> u32;
    284 285 MsiBeginTransaction = begin_transaction(a: *const L, b: u32, c: *mut u32, d: *mut usize) -> u32;
    289 290 MsiEnumComponentsEx = enum_components_ex(a: *const L, b: u32, c: u32, d: *mut L, e: *mut i32, f: *mut L, g: *mut u32) -> u32;
    291 292 MsiEnumClientsEx = enum_clients_ex(a: *const L, b: *const L, c: u32, d: u32, e: *mut L, f: *mut i32, g: *mut L, h: *mut u32) -> u32;
    293 294 MsiGetComponentPathEx = get_component_path_ex(a: *const L, b: *const L, c: *const L, d: i32, e: *mut L, f: *mut u32) -> i32;
}

alone! {
    7 MsiCloseAllHandles = close_all_handles() -> u32;
    8 MsiCloseHandle = close_handle(a: u32) -> u32;
    17 MsiCreateRecord = create_record(a: u32) -> u32;
    20 MsiDatabaseCommit = database_commit(a: u32) -> u32;
    35 MsiEnableUIPreview = enable_ui_preview(a: u32, b: *mut u32) -> u32;
    48 MsiGetLastErrorRecord = get_last_error_record() -> u32;
    49 MsiGetActiveDatabase = get_active_database(a: u32) -> u32;
    52 MsiGetDatabaseState = get_database_state(a: u32) -> i32;
    63 MsiGetLanguage = get_language(a: u32) -> u16;
    64 MsiGetMode = get_mode(a: u32, b: i32) -> i32;
    103 MsiProcessMessage = process_message(a: u32, b: i32, c: u32) -> i32;
    114 MsiRecordDataSize = record_data_size(a: u32, b: u32) -> u32;
    115 MsiRecordGetFieldCount = record_get_field_count(a: u32) -> u32;
    116 MsiRecordGetInteger = record_get_integer(a: u32, b: u32) -> i32;
    119 MsiRecordIsNull = record_is_null(a: u32, b: u32) -> i32;
    120 MsiRecordReadStream = record_read_stream(a: u32, b: u32, c: *mut u8, d: *mut u32) -> u32;
    121 MsiRecordSetInteger = record_set_integer(a: u32, b: u32, c: i32) -> u32;
    140 MsiSetInstallLevel = set_install_level(a: u32, b: i32) -> u32;
    141 MsiSetInternalUI = set_internal_ui(a: i32, b: *mut usize) -> i32;
    142 MsiVerifyDiskSpace = verify_disk_space(a: u32) -> u32;
    143 MsiSetMode = set_mode(a: u32, b: i32, c: i32) -> u32;
    149 MsiSummaryInfoGetPropertyCount = summary_info_get_property_count(a: u32, b: *mut u32) -> u32;
    151 MsiSummaryInfoPersist = summary_info_persist(a: u32) -> u32;
    158 MsiViewClose = view_close(a: u32) -> u32;
    159 MsiViewExecute = view_execute(a: u32, b: u32) -> u32;
    160 MsiViewFetch = view_fetch(a: u32, b: *mut u32) -> u32;
    163 MsiViewModify = view_modify(a: u32, b: i32, c: u32) -> u32;
    166 MsiViewGetColumnInfo = view_get_column_info(a: u32, b: i32, c: *mut u32) -> u32;
    167 MsiRecordClearData = record_clear_data(a: u32) -> u32;
    182 DllGetVersion = get_version(a: *mut u32) -> u32;
    281 MsiSetExternalUIRecord = set_external_ui_record(a: Option<RecordHandler>, b: u32, c: usize, d: *mut Option<RecordHandler>) -> u32;
    286 MsiEndTransaction = end_transaction(a: i32) -> u32;
    287 MsiJoinTransaction = join_transaction(a: u32, b: u32, c: *mut usize) -> u32;
}
