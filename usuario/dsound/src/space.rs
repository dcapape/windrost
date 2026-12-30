//! Sound in space: how loud each side hears a buffer according to where it is, and how its pitch
//! changes when it moves.

pub type Vector = [f32; 3];

/// Metres per second.
const SPEED_OF_SOUND: f32 = 343.3;
const FASTEST_DOPPLER: f32 = 4.0;

/// `DS3DBUFFER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    pub size: u32,
    pub position: Vector,
    pub velocity: Vector,
    /// The inner angle and the outer one, in degrees.
    pub cone: [u32; 2],
    pub cone_direction: Vector,
    pub outside_volume: i32,
    pub least: f32,
    pub most: f32,
    pub mode: u32,
}

/// `DS3DLISTENER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ears {
    pub size: u32,
    pub position: Vector,
    pub velocity: Vector,
    pub front: Vector,
    pub top: Vector,
    pub distance: f32,
    pub rolloff: f32,
    pub doppler: f32,
}

const _: () = assert!(size_of::<Place>() == 64 && size_of::<Ears>() == 64);

pub const NORMAL: u32 = 0;
pub const RELATIVE: u32 = 1;
pub const DISABLED: u32 = 2;

impl Default for Place {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            position: [0.0; 3],
            velocity: [0.0; 3],
            cone: [360; 2],
            cone_direction: [0.0, 0.0, 1.0],
            outside_volume: 0,
            least: 1.0,
            most: 1_000_000_000.0,
            mode: NORMAL,
        }
    }
}

impl Default for Ears {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            position: [0.0; 3],
            velocity: [0.0; 3],
            front: [0.0, 0.0, 1.0],
            top: [0.0, 1.0, 0.0],
            distance: 1.0,
            rolloff: 1.0,
            doppler: 1.0,
        }
    }
}

/// What has been asked for and what is in use. They are the same until something is left for
/// `CommitDeferredSettings`.
#[derive(Clone, Copy, Default)]
pub struct Settings<T> {
    pub wanted: T,
    pub used: T,
}

impl<T: Copy> Settings<T> {
    pub fn change(&mut self, is_deferred: bool, change: impl Fn(&mut T)) {
        change(&mut self.wanted);
        if !is_deferred {
            change(&mut self.used);
        }
    }

    pub fn commit(&mut self) {
        self.used = self.wanted;
    }
}

pub type Listener = Settings<Ears>;

fn minus(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// To the right is positive: the axes are those of the left hand.
fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: Vector) -> f32 {
    libm::sqrtf(dot(a, a))
}

/// What the sound of each side is multiplied by, and its pitch.
pub fn hear(place: &Place, ears: &Ears) -> ([f32; 2], f32) {
    let (from, velocity) = match place.mode {
        DISABLED => return ([1.0; 2], 1.0),
        RELATIVE => (place.position, place.velocity),
        _ => (
            minus(place.position, ears.position),
            minus(place.velocity, ears.velocity),
        ),
    };
    let distance = length(from);
    // From the nearest one on, double the distance is half as loud. From the farthest one on it
    // does not go down any more.
    let far = distance.clamp(place.least, place.most.max(place.least));
    let mut volume = place.least / (place.least + ears.rolloff * (far - place.least)).max(1e-9);
    if distance > 0.0 && place.cone[0] < 360 {
        let along =
            -dot(from, place.cone_direction) / (distance * length(place.cone_direction)).max(1e-9);
        let angle = 2.0 * libm::acosf(along.clamp(-1.0, 1.0)).to_degrees();
        let [inside, outside] = place.cone.map(|angle| angle as f32);
        let part = match angle {
            _ if angle <= inside => 0.0,
            _ if angle >= outside => 1.0,
            _ => (angle - inside) / (outside - inside),
        };
        let quiet = crate::engine::loudness(place.outside_volume);
        volume *= 1.0 + (quiet - 1.0) * part;
    }
    // How far to the right, from -1 to 1. Relative to the head, the axes are those of the head.
    let right = match place.mode {
        RELATIVE => [1.0, 0.0, 0.0],
        _ => cross(ears.top, ears.front),
    };
    let side = match distance * length(right) {
        0.0 => 0.0,
        size => (dot(from, right) / size).clamp(-1.0, 1.0),
    };
    // Both together are always just as strong.
    let sides = [(1.0 - side) * 0.5, (1.0 + side) * 0.5].map(|part| libm::sqrtf(part) * volume);
    let pitch = match distance {
        0.0 => 1.0,
        distance => {
            let away = dot(velocity, from) / distance * ears.distance * ears.doppler;
            let speed = (SPEED_OF_SOUND + away).max(SPEED_OF_SOUND / FASTEST_DOPPLER);
            SPEED_OF_SOUND / speed
        }
    };
    (sides, pitch)
}
