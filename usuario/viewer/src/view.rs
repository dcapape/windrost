//! How big a picture is seen, and which part of it.

/// The place of a picture in the window: where its corner is, and how much each of its pixels takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    picture: (f64, f64),
    window: (f64, f64),
    /// The small ones are also seen as big as the window.
    grows: bool,
    is_whole: bool,
    place: Place,
}

/// How many pixels of the screen one of the picture can take.
const MOST: f64 = 64.0;

fn size((width, height): (u32, u32)) -> (f64, f64) {
    (width.max(1).into(), height.max(1).into())
}

impl View {
    /// The whole picture, in the middle.
    pub fn new(picture: (u32, u32), window: (u32, u32), grows: bool) -> Self {
        let mut view = Self {
            picture: size(picture),
            window: size(window),
            grows,
            is_whole: true,
            place: Place {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
        };
        view.show_whole();
        view
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// Whether there is something outside the window.
    pub fn can_move(&self) -> bool {
        let scale = self.place.scale;
        self.picture.0 * scale > self.window.0 + 0.5 || self.picture.1 * scale > self.window.1 + 0.5
    }

    /// The scale at which all of it is seen.
    fn whole(&self) -> f64 {
        let fits = (self.window.0 / self.picture.0).min(self.window.1 / self.picture.1);
        if self.grows { fits } else { fits.min(1.0) }
    }

    pub fn show_whole(&mut self) {
        self.is_whole = true;
        self.place.scale = self.whole();
        self.settle();
    }

    /// In the middle what is smaller than the window, and without a gap at the sides of the rest.
    fn settle(&mut self) {
        let side = |at: f64, picture: f64, window: f64| {
            let room = window - picture * self.place.scale;
            if room >= 0.0 {
                room / 2.0
            } else {
                at.clamp(room, 0.0)
            }
        };
        let x = side(self.place.x, self.picture.0, self.window.0);
        let y = side(self.place.y, self.picture.1, self.window.1);
        (self.place.x, self.place.y) = (x, y);
    }

    /// Changes the scale without moving what is at a point of the window.
    fn scale_to(&mut self, (x, y): (f64, f64), scale: f64) {
        let whole = self.whole();
        let scale = scale.min(MOST.max(whole));
        if scale <= whole {
            return self.show_whole();
        }
        let change = scale / self.place.scale;
        self.place = Place {
            x: x - (x - self.place.x) * change,
            y: y - (y - self.place.y) * change,
            scale,
        };
        self.is_whole = false;
        self.settle();
    }

    pub fn zoom(&mut self, at: (i32, i32), factor: f64) {
        let scale = self.place.scale * factor;
        // Each pixel in its own, if it goes past it.
        let passes = (self.place.scale - 1.0) * (scale - 1.0) < -1e-9;
        self.scale_to((at.0.into(), at.1.into()), if passes { 1.0 } else { scale });
    }

    /// Each pixel of the picture in one of the screen.
    pub fn show_actual(&mut self, at: (i32, i32)) {
        self.scale_to((at.0.into(), at.1.into()), 1.0);
    }

    pub fn move_by(&mut self, x: i32, y: i32) {
        self.place.x += f64::from(x);
        self.place.y += f64::from(y);
        self.settle();
    }

    /// The window has another size. What was in the middle goes on there.
    pub fn resize(&mut self, window: (u32, u32)) {
        let old = self.window;
        self.window = size(window);
        if self.is_whole || self.place.scale <= self.whole() {
            return self.show_whole();
        }
        self.place.x += (self.window.0 - old.0) / 2.0;
        self.place.y += (self.window.1 - old.1) / 2.0;
        self.settle();
    }

    /// The part that is seen, from zero to one: left, top, right and bottom.
    pub fn seen(&self) -> [f32; 4] {
        let Place { x, y, scale } = self.place;
        let part = |at: f64, window: f64, picture: f64| {
            let whole = picture * scale;
            let start = (-at / whole).clamp(0.0, 1.0);
            let end = ((window - at) / whole).clamp(0.0, 1.0);
            (start as f32, end as f32)
        };
        let (left, right) = part(x, self.window.0, self.picture.0);
        let (top, bottom) = part(y, self.window.1, self.picture.1);
        [left, top, right, bottom]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What there is of the picture at a point of the window.
    fn under(view: &View, (x, y): (i32, i32)) -> (f64, f64) {
        let place = view.place();
        let part = |at: i32, start: f64| (f64::from(at) - start) / place.scale;
        (part(x, place.x), part(y, place.y))
    }

    #[test]
    fn all_of_it() {
        let view = View::new((2000, 1000), (1000, 1000), false);
        assert_eq!(
            view.place(),
            Place {
                x: 0.0,
                y: 250.0,
                scale: 0.5
            }
        );
        assert!(!view.can_move());
        // The small ones stay as they are, except the videos.
        let small = View::new((100, 50), (1000, 1000), false);
        assert_eq!(
            small.place(),
            Place {
                x: 450.0,
                y: 475.0,
                scale: 1.0
            }
        );
        assert_eq!(View::new((100, 50), (1000, 1000), true).place().scale, 10.0);
    }

    #[test]
    fn what_is_under_the_pointer_stays() {
        let mut view = View::new((4000, 3000), (1000, 750), false);
        let at = (200, 600);
        let before = under(&view, at);
        for _ in 0..6 {
            view.zoom(at, 1.25);
            let now = under(&view, at);
            assert!((now.0 - before.0).abs() < 1e-6 && (now.1 - before.1).abs() < 1e-6);
        }
        for _ in 0..20 {
            view.zoom(at, 0.8);
        }
        assert_eq!(
            view.place(),
            View::new((4000, 3000), (1000, 750), false).place()
        );
    }

    #[test]
    fn it_stops_at_its_real_size_and_has_an_end() {
        let mut view = View::new((4000, 3000), (1000, 750), false);
        view.zoom((500, 375), 3.5);
        view.zoom((500, 375), 1.25);
        assert_eq!(view.place().scale, 1.0);
        view.zoom((500, 375), 1.25);
        assert_eq!(view.place().scale, 1.25);
        view.zoom((500, 375), 1e6);
        assert_eq!(view.place().scale, MOST);
    }

    #[test]
    fn no_gaps_at_the_sides() {
        let mut view = View::new((1000, 1000), (500, 500), false);
        view.show_actual((250, 250));
        view.move_by(10_000, -10_000);
        assert_eq!(
            view.place(),
            Place {
                x: 0.0,
                y: -500.0,
                scale: 1.0
            }
        );
        assert!(view.can_move());
        view.resize((2000, 400));
        assert_eq!(view.place().x, 500.0);
    }

    #[test]
    fn the_part_that_is_seen() {
        let mut view = View::new((1000, 500), (1000, 500), true);
        assert_eq!(view.seen(), [0.0, 0.0, 1.0, 1.0]);
        view.zoom((0, 0), 2.0);
        assert_eq!(view.seen(), [0.0, 0.0, 0.5, 0.5]);
        view.move_by(-5000, 0);
        assert_eq!(view.seen(), [0.5, 0.0, 1.0, 0.5]);
    }
}
