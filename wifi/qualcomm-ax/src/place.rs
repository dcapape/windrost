//! Where each thing is in the memory that is shared with the card.

/// What the parts are aligned to.
const PAGE: usize = 4096;

/// A part, and where the next one starts.
const fn after(start: usize, size: usize) -> usize {
    (start + size).next_multiple_of(PAGE)
}

/// What there is of each conversation that goes through the bus: 128 of them, two lists of news and one
/// of orders.
pub const CONVERSATIONS: usize = 0;
pub const NEWS: usize = after(CONVERSATIONS, 128 * 44);
pub const ORDERS: usize = NEWS + 1024;
/// The lists themselves, each one aligned to its size.
pub const NEWS_LISTS: [usize; 2] = [NEWS + 2048, after(NEWS, PAGE)];
pub const ORDER_LIST: usize = after(NEWS_LISTS[1], 256 * 16);
pub const OUT_LIST: usize = ORDER_LIST + 2048;
pub const IN_LIST: usize = OUT_LIST + 1024;

/// What is said through there, one thing at a time, and what is heard.
pub const SAID: usize = after(ORDER_LIST, PAGE);
pub const SAID_SIZE: usize = 8192;
pub const HEARD: usize = after(SAID, SAID_SIZE);
pub const HEARD_SIZE: usize = 8192;
pub const HEARD_COUNT: usize = 64;

/// The program, in pieces, and the list of them.
pub const PIECES: usize = after(HEARD, HEARD_SIZE * HEARD_COUNT);
pub const PROGRAM: usize = after(PIECES, PAGE);
pub const PROGRAM_SIZE: usize = 6 << 20;
/// The program of another part of the chip. There is room to align it to 64 KB.
pub const SECOND: usize = after(PROGRAM, PROGRAM_SIZE);
pub const SECOND_ALIGNMENT: usize = 1 << 16;
pub const SECOND_SIZE: usize = 512 << 10;
/// What the program asks for.
pub const LENT: usize = after(SECOND, SECOND_SIZE + SECOND_ALIGNMENT);
pub const LENT_SIZE: usize = 12 << 20;

/// Where the card writes how far it has gone in each ring, and where it is told the same of those that
/// have no register.
pub const THEIRS: usize = after(LENT, LENT_SIZE);
pub const OWN: usize = THEIRS + 2048;
pub const RINGS: usize = after(THEIRS, PAGE);
pub const RINGS_SIZE: usize = 640 << 10;

/// What goes out through the copy engines and what comes in, for each one that is used.
pub const MESSAGES_OUT: usize = after(RINGS, RINGS_SIZE);
pub const MESSAGE: usize = 2048;
pub const MESSAGES: usize = after(MESSAGES_OUT, MESSAGE * (16 + 32 + 32));
pub const MESSAGES_IN: usize = 128;

/// With this the chip notes which frames go together.
pub const LINKS: usize = after(MESSAGES, MESSAGE * (3 * MESSAGES_IN));
pub const LINK: usize = 128;
pub const LINK_COUNT: usize = 8192;
/// What is added to the number of each one in the last family.
pub const FIRST_LINK: u32 = 0x4000;
/// What it notes of each priority of the network: in what order its frames go.
pub const QUEUES: usize = after(LINKS, LINK * LINK_COUNT);
pub const QUEUE: usize = 512;
pub const QUEUE_COUNT: usize = 17;

/// The frames that come in.
pub const FRAMES_IN: usize = after(QUEUES, QUEUE * QUEUE_COUNT);
pub const FRAME: usize = 2048;
pub const FRAMES_IN_COUNT: usize = 1024;
/// And those that go out, first the data and then the rest.
pub const FRAMES_OUT: usize = after(FRAMES_IN, FRAME * FRAMES_IN_COUNT);
pub const FRAMES_OUT_COUNT: usize = 256;
pub const OTHERS_OUT: usize = after(FRAMES_OUT, FRAME * FRAMES_OUT_COUNT);
pub const OTHERS_OUT_COUNT: usize = 32;

/// How much memory has to be shared with the card, all of it together.
pub const MEMORY: usize = after(OTHERS_OUT, FRAME * OTHERS_OUT_COUNT);

// Those that have to be aligned to something else.
const _: () = {
    assert!(NEWS_LISTS[0].is_multiple_of(512) && NEWS_LISTS[1].is_multiple_of(4096));
    assert!(ORDER_LIST.is_multiple_of(2048));
    assert!(OUT_LIST.is_multiple_of(1024) && IN_LIST.is_multiple_of(1024));
    assert!(NEWS_LISTS[0] + 512 <= NEWS_LISTS[1] && ORDERS + 44 <= NEWS_LISTS[0]);
};
