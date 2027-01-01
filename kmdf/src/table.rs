//! The table of functions. Their numbers are those of `wdffuncenum.h`, from Microsoft.

use crate::names::NAMES;
use crate::nt::*;
use crate::{
    children, device, dma, driver, interrupt, locks, memory, object, pnp, properties, queue,
    registry, request, resources, target, usb, work,
};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const MAJOR: u32 = 1;
pub const MINOR: u32 = 33;
/// Those of the last version. The previous ones only have fewer.
pub const COUNT: usize = 458;

struct Table([*const c_void; COUNT]);

// SAFETY: it does not change.
unsafe impl Sync for Table {}

pub fn address() -> *const *const c_void {
    TABLE.0.as_ptr()
}

/// For what here has nothing to do: to say how the energy or the processors are chosen, for example. As a
/// status, it is that it has gone well.
extern "win64" fn nothing() -> u64 {
    0
}

/// One that is not here. It is said once.
unsafe extern "win64" fn missing<const AT: usize>(globals: *const driver::Globals) -> u64 {
    static SAID: [AtomicBool; COUNT] = [const { AtomicBool::new(false) }; COUNT];
    let (name, has_status) = NAMES[AT];
    if !SAID[AT].swap(true, Relaxed) {
        let driver = driver::Globals::name(globals);
        DbgPrint(
            c"KMDF: %s usa %s, y no hay.\n".as_ptr(),
            driver,
            name.as_ptr(),
        );
    }
    if has_status {
        u64::from(NOT_SUPPORTED as u32)
    } else {
        0
    }
}

macro_rules! table {
    (missing: $($at:literal)*; $($number:literal = $function:path;)*) => {
        const TABLE_OF_MISSING: [*const c_void; COUNT] = [$(missing::<$at> as *const c_void),*];

        static TABLE: Table = {
            let mut all = TABLE_OF_MISSING;
            $(all[$number] = $function as *const c_void;)*
            Table(all)
        };
    };
}

table! {
    missing:
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34
    35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66
    67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98
    99 100 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119 120 121 122
    123 124 125 126 127 128 129 130 131 132 133 134 135 136 137 138 139 140 141 142 143 144 145 146
    147 148 149 150 151 152 153 154 155 156 157 158 159 160 161 162 163 164 165 166 167 168 169 170
    171 172 173 174 175 176 177 178 179 180 181 182 183 184 185 186 187 188 189 190 191 192 193 194
    195 196 197 198 199 200 201 202 203 204 205 206 207 208 209 210 211 212 213 214 215 216 217 218
    219 220 221 222 223 224 225 226 227 228 229 230 231 232 233 234 235 236 237 238 239 240 241 242
    243 244 245 246 247 248 249 250 251 252 253 254 255 256 257 258 259 260 261 262 263 264 265 266
    267 268 269 270 271 272 273 274 275 276 277 278 279 280 281 282 283 284 285 286 287 288 289 290
    291 292 293 294 295 296 297 298 299 300 301 302 303 304 305 306 307 308 309 310 311 312 313 314
    315 316 317 318 319 320 321 322 323 324 325 326 327 328 329 330 331 332 333 334 335 336 337 338
    339 340 341 342 343 344 345 346 347 348 349 350 351 352 353 354 355 356 357 358 359 360 361 362
    363 364 365 366 367 368 369 370 371 372 373 374 375 376 377 378 379 380 381 382 383 384 385 386
    387 388 389 390 391 392 393 394 395 396 397 398 399 400 401 402 403 404 405 406 407 408 409 410
    411 412 413 414 415 416 417 418 419 420 421 422 423 424 425 426 427 428 429 430 431 432 433 434
    435 436 437 438 439 440 441 442 443 444 445 446 447 448 449 450 451 452 453 454 455 456 457;
    0 = children::create;
    1 = children::get_device;
    2 = children::get_child;
    3 = children::get_address;
    4 = children::begin_scan;
    5 = children::end_scan;
    6 = children::begin;
    7 = children::next;
    8 = children::end;
    9 = children::add;
    10 = children::remove;
    11 = children::all_seen;
    13 = memory::create_collection;
    14 = memory::count;
    15 = memory::add;
    16 = memory::remove;
    17 = memory::remove_at;
    18 = memory::item;
    19 = memory::first;
    20 = memory::last;
    21 = dma::create_common;
    22 = dma::common_address;
    23 = dma::common_place;
    24 = dma::common_size;
    25 = device::init_control;
    26 = device::init_shutdown;
    27 = device::finish_control;
    28 = device::get_state;
    29 = device::set_state;
    30 = device::of_object;
    31 = device::get_object;
    32 = device::get_below;
    33 = device::get_bus;
    34 = pnp::dispatch_seen;
    39 = device::get_driver;
    40 = device::get_name;
    42 = device::get_target;
    43 = device::get_phase;
    46 = device::set_idle;
    47 = device::set_wake;
    48 = device::open_key;
    50 = device::set_characteristics;
    51 = device::get_characteristics;
    52 = device::get_alignment;
    53 = device::set_alignment;
    54 = device::init_free;
    55 = device::init_callbacks;
    57 = nothing;
    61 = device::init_io;
    62 = device::init_exclusive;
    63 = nothing;
    64 = nothing;
    66 = device::init_kind;
    67 = device::init_name;
    68 = device::init_security;
    69 = nothing;
    70 = device::init_characteristics;
    71 = device::init_files;
    72 = device::init_requests;
    73 = device::init_before;
    74 = device::init_in_caller;
    75 = device::create;
    76 = nothing;
    77 = device::create_interface;
    78 = device::set_interface;
    79 = device::get_interface;
    80 = device::create_link;
    81 = properties::query;
    82 = properties::query_memory;
    83 = device::set_capabilities;
    84 = nothing;
    85 = children::set_bus;
    87 = device::set_failed;
    88 = nothing;
    89 = nothing;
    90 = device::get_file;
    91 = queue::enqueue;
    92 = device::get_default_queue;
    93 = device::route;
    94 = dma::create;
    95 = dma::get_maximum;
    96 = dma::get_pieces;
    97 = dma::set_pieces;
    98 = dma::create_transaction;
    99 = dma::begin;
    100 = dma::begin_request;
    101 = dma::execute;
    102 = dma::release;
    103 = dma::completed;
    104 = dma::completed_with;
    105 = dma::completed_last;
    106 = dma::get_done;
    107 = dma::set_maximum;
    108 = dma::get_request;
    109 = dma::get_current;
    110 = dma::get_device;
    111 = work::create_dpc;
    112 = work::queue_dpc;
    113 = work::cancel_dpc;
    114 = work::parent;
    115 = work::kernel_dpc;
    116 = driver::create;
    117 = driver::registry_path;
    118 = driver::kernel_object;
    119 = registry::open_parameters;
    120 = driver::of_kernel_object;
    121 = driver::register_trace;
    122 = driver::version_text;
    123 = driver::is_version_available;
    124 = device::init_bus;
    125 = device::init_key;
    126 = device::init_property;
    127 = device::init_property_memory;
    129 = device::init_filter;
    130 = children::init_default;
    131 = pnp::fdo_query_interface;
    132 = children::get_default;
    137 = device::file_name;
    138 = device::file_flags;
    139 = device::file_device;
    140 = device::file_object;
    141 = interrupt::create;
    142 = interrupt::queue_dpc;
    143 = interrupt::synchronize;
    144 = interrupt::acquire;
    145 = interrupt::release;
    146 = interrupt::enable;
    147 = interrupt::disable;
    148 = interrupt::kernel_interrupt;
    149 = interrupt::information;
    150 = nothing;
    151 = interrupt::get_device;
    152 = queue::create;
    153 = queue::get_state;
    154 = queue::start;
    155 = queue::stop;
    156 = queue::stop_and_wait;
    157 = queue::get_device;
    158 = queue::next;
    159 = queue::next_of_file;
    160 = queue::find_request;
    161 = queue::retrieve_found;
    162 = queue::drain_and_wait;
    163 = queue::drain;
    164 = queue::purge_and_wait;
    165 = queue::purge_queue;
    166 = queue::notify;
    167 = target::create;
    168 = target::open;
    169 = target::close_for_removal;
    170 = target::close;
    171 = target::start;
    172 = target::stop;
    173 = target::get_state;
    174 = target::get_device;
    175 = target::query_property;
    176 = target::query_property_memory;
    177 = target::query_interface;
    178 = target::kernel_device;
    179 = target::kernel_bus;
    180 = target::kernel_file;
    182 = target::read;
    183 = target::format_read;
    184 = target::write;
    185 = target::format_write;
    186 = target::ioctl;
    187 = target::format_ioctl;
    188 = target::internal;
    189 = target::format_internal;
    192 = memory::create;
    193 = memory::create_borrowed;
    194 = memory::get;
    195 = memory::assign;
    196 = memory::copy_out;
    197 = memory::copy_in;
    198 = memory::create_lookaside;
    199 = memory::from_lookaside;
    201 = driver::miniport_unload;
    202 = object::context;
    203 = object::add_context;
    204 = object::of_context;
    205 = object::refer_object;
    206 = object::leave_object;
    207 = object::create;
    208 = object::delete_object;
    211 = children::init_callbacks;
    212 = children::init_device;
    213 = children::init_instance;
    214 = children::init_hardware;
    215 = children::init_compatible;
    216 = children::init_text;
    217 = children::init_language;
    218 = children::init_raw;
    219 = children::mark_missing;
    221 = children::get_parent;
    222 = children::get_id;
    223 = children::get_place;
    224 = children::set_place;
    229 = registry::open;
    230 = registry::create;
    231 = registry::close;
    232 = registry::get_handle;
    233 = registry::remove_key;
    234 = registry::remove_value;
    235 = registry::query;
    236 = registry::query_memory;
    237 = registry::query_texts;
    238 = registry::query_unicode;
    239 = registry::query_text;
    240 = registry::query_number;
    241 = registry::assign;
    242 = registry::assign_memory;
    243 = registry::assign_texts;
    244 = registry::assign_unicode;
    245 = registry::assign_text;
    246 = registry::assign_number;
    247 = request::create;
    248 = request::create_from_irp;
    249 = request::reuse;
    250 = target::change_target;
    251 = target::format_same;
    252 = target::format_stack;
    253 = target::send;
    254 = target::get_status;
    255 = request::mark_cancelable;
    256 = request::unmark_cancelable;
    257 = request::is_cancelled;
    258 = target::cancel_sent;
    259 = request::is_32_bit;
    260 = target::set_call;
    261 = target::get_completion;
    262 = target::allocate_timer;
    263 = request::complete;
    264 = request::complete_boosted;
    265 = request::complete_with;
    266 = request::get_parameters;
    267 = request::input_memory;
    268 = request::output_memory;
    269 = request::input_buffer;
    270 = request::output_buffer;
    271 = request::input_mdl;
    272 = request::output_mdl;
    273 = request::user_input;
    274 = request::user_output;
    275 = request::set_information;
    276 = request::get_information;
    277 = request::get_file;
    278 = request::lock_user_read;
    279 = request::lock_user_write;
    280 = request::get_mode;
    281 = queue::forward;
    282 = request::get_queue;
    283 = queue::requeue;
    284 = queue::acknowledge;
    285 = request::get_irp;
    302 = resources::append;
    303 = resources::insert;
    304 = resources::count;
    305 = resources::get;
    306 = resources::remove;
    307 = resources::remove_one;
    308 = memory::create_text;
    309 = memory::get_text;
    310 = locks::acquire_object;
    311 = locks::release_object;
    312 = locks::create_wait;
    313 = locks::acquire_wait;
    314 = locks::release_wait;
    315 = locks::create_spin;
    316 = locks::acquire_spin;
    317 = locks::release_spin;
    318 = work::create_timer;
    319 = work::start_timer;
    320 = work::stop_timer;
    321 = work::parent;
    322 = usb::create;
    323 = usb::information;
    324 = usb::device_descriptor;
    325 = usb::configuration;
    326 = usb::query_text;
    327 = usb::allocate_text;
    328 = usb::format_for_text;
    329 = usb::count_interfaces;
    330 = usb::select_configuration;
    331 = usb::configuration_handle;
    332 = usb::frame_number;
    333 = usb::control;
    334 = usb::format_for_control;
    335 = usb::is_connected;
    336 = usb::reset_port;
    337 = usb::cycle_port;
    338 = usb::format_for_cycle;
    339 = usb::send_urb;
    340 = usb::format_for_urb;
    341 = usb::pipe_information;
    342 = usb::is_in;
    343 = usb::is_out;
    344 = usb::pipe_kind;
    345 = usb::do_not_check;
    346 = usb::write;
    347 = usb::format_for_write;
    348 = usb::read;
    349 = usb::format_for_read;
    350 = usb::read_always;
    351 = usb::abort;
    352 = usb::format_for_abort;
    353 = usb::reset;
    354 = usb::format_for_reset;
    355 = usb::send_urb;
    356 = usb::format_for_urb;
    357 = usb::interface_number;
    358 = usb::count_endpoints;
    359 = usb::interface_descriptor;
    360 = usb::select_setting;
    361 = usb::endpoint;
    362 = usb::interface;
    363 = usb::chosen_setting;
    364 = usb::count_pipes;
    365 = usb::configured_pipe;
    366 = usb::pipe_handle;
    379 = work::create_work;
    380 = work::queue_work;
    381 = work::parent;
    382 = work::flush_work;
    383 = dma::create_common_with;
    385 = dma::get_adapter;
    386 = usb::count_settings;
    389 = nothing;
    393 = request::mark_cancelable_new;
    394 = request::is_reserved;
    403 = nothing;
    406 = dma::begin_at;
    416 = interrupt::queue_work;
    418 = queue::stop_and_purge;
    419 = queue::stop_and_purge_and_wait;
    420 = target::purge;
    421 = usb::create_with;
    422 = usb::no_capability;
    423 = usb::create_urb;
    424 = usb::create_isochronous_urb;
    428 = nothing;
    429 = nothing;
    430 = nothing;
    432 = device::init_io_new;
    433 = properties::query_new;
    434 = properties::query_new_memory;
    436 = properties::init_query_new;
    438 = nothing;
    439 = nothing;
    444 = dma::set_only_once;
    447 = request::get_process;
    457 = device::set_interface;
}
