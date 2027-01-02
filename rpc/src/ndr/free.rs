//! Freeing what the arguments of a call have in the memory of the program, as a server does after
//! answering. What fails is left as it is: there is nobody to tell.

use super::*;

impl Stub<'_> {
    unsafe fn free_type(&mut self, kind: Type, at: *mut u8) {
        if let Type::Complex(format) = kind {
            self.free(format, at);
        }
    }

    unsafe fn free_pointer(&mut self, format: *const u8, place: *mut u8) {
        let target: *mut u8 = number(place, 0);
        if target.is_null() {
            return;
        }
        if *format == fc::FP {
            // Several can point to the same.
            if self.full.iter().any(|one| one.1 == target) {
                return;
            }
            self.full.push((0, target));
        }
        if let Ok(kind) = pointee(format) {
            self.free_type(kind, target);
        }
        if *format.add(1) & (pointer::DONT_FREE | pointer::ON_STACK) == 0
            && let Some(free) = self.message.free
        {
            free(target);
        }
    }

    unsafe fn free_layout(
        &mut self,
        layout: *const u8,
        mut pointers: Option<*const u8>,
        at: *mut u8,
    ) {
        let mut members = Vec::new();
        _ = self.layout(layout, |member, offset| {
            members.push((member, offset));
            Ok(())
        });
        for (member, offset) in members {
            let place = at.add(offset);
            match member {
                Member::Base(_) => {}
                Member::Inline(format) => self.free_pointer(format, place),
                Member::Pointer => {
                    if let Some(format) = pointers {
                        self.free_pointer(format, place);
                        pointers = Some(format.add(4));
                    }
                }
                Member::Embedded(format) => self.free(format, place),
            }
        }
    }

    unsafe fn free_array(&mut self, format: *const u8, at: *mut u8) -> Result {
        let array = self.array(format)?;
        let Some(layout) = array.layout else {
            return Ok(());
        };
        let count = match (array.variance, array.conformance) {
            (Some(described), _) | (None, Some(described)) => self.correlate(described, at)?,
            _ => array.count as u64,
        };
        for index in 0..count as usize {
            self.free_layout(layout, None, at.add(index * array.element));
        }
        Ok(())
    }

    /// What hangs from it, not itself.
    pub(super) unsafe fn free(&mut self, format: *const u8, at: *mut u8) {
        if at.is_null() || self.deeper().is_err() {
            return;
        }
        match *format {
            code if is_pointer(code) => self.free_pointer(format, at),
            fc::BOGUS_STRUCT => {
                let before = core::mem::replace(&mut self.message.memory, at);
                self.free_layout(format.add(8), follow(format, 6), at);
                if let Some(array) = follow(format, 4) {
                    let size: usize = number::<u16>(format, 2).into();
                    self.free(array, at.add(size));
                }
                self.message.memory = before;
            }
            fc::BOGUS_ARRAY => _ = self.free_array(format, at),
            fc::HARD_STRUCT => {
                let hard = write::Hard::read(format);
                if let Some(format) = hard.union {
                    self.free(format, at.add(hard.copied + hard.grows));
                }
            }
            fc::ENCAPSULATED_UNION => {
                let shape = *format.add(1);
                if let Some(tag) = read_integer(shape & 0x0F, at) {
                    self.free_case(format, tag, at.add((shape >> 4).into()));
                }
            }
            fc::UNION => {
                if let Ok(tag) = self.correlate(format.add(2), at) {
                    self.free_case(format, tag as i64, at);
                }
            }
            fc::INTERFACE => {
                let object: u64 = number(at, 0);
                if object != 0 {
                    at.cast::<u64>().write_unaligned(0);
                    self.hooks.release_interface(object);
                }
            }
            fc::USER_MARSHAL => {
                if let Ok(functions) = self.user_functions(format) {
                    let mut call = self.user_call(format);
                    (functions.free)(&mut call.flags, at);
                }
            }
            fc::TRANSMIT_AS | fc::REPRESENT_AS => {
                if let Ok(functions) = self.xmit_functions(format) {
                    self.message.presented = at;
                    (functions.free_presented)(&mut self.message);
                }
            }
            _ => {}
        }
        self.depth -= 1;
    }

    unsafe fn free_case(&mut self, format: *const u8, tag: i64, at: *mut u8) {
        if let Ok((cases, _)) = self.cases(format)
            && let Ok(kind) = self.case(cases, tag)
        {
            self.free_type(kind, at);
        }
    }
}
