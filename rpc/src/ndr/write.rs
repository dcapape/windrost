//! Writing. What the pointers of a structure point to goes after the whole of it, in order.

use super::*;

/// What has to be written after what has it.
pub(super) enum Deferred {
    Pointee {
        format: *const u8,
        target: *mut u8,
        memory: *mut u8,
    },
    Interface {
        object: u64,
        id: [u8; 16],
    },
    User {
        format: *const u8,
        object: *mut u8,
    },
}

impl Stub<'_> {
    fn align_writing(&mut self, to: usize) {
        self.data.resize(self.data.len().next_multiple_of(to), 0);
    }

    fn put(&mut self, value: u32) {
        self.align_writing(4);
        self.data.extend(value.to_le_bytes());
    }

    /// Sizes are of 32 bits in the message.
    fn put_size(&mut self, value: u64) -> Result {
        self.put(u32::try_from(value).map_err(|_| error::INVALID_BOUND)?);
        Ok(())
    }

    unsafe fn copy(&mut self, from: *const u8, size: usize) {
        if size != 0 {
            self.data
                .extend_from_slice(core::slice::from_raw_parts(from, size));
        }
    }

    pub(super) unsafe fn write_base(&mut self, code: u8, from: *const u8) -> Result {
        let (size, _) = base(code).ok_or(error::CANNOT_SUPPORT)?;
        self.align_writing(size);
        match code {
            fc::IGNORE => self.data.extend([0; 4]),
            fc::ENUM16 => match u16::try_from(number::<u32>(from, 0)) {
                Ok(value @ ..=0x7FFF) => self.data.extend(value.to_le_bytes()),
                _ => return Err(error::ENUM_OUT_OF_RANGE),
            },
            // Of those that are larger in memory, the low part.
            _ => self.copy(from, size),
        }
        Ok(())
    }

    /// With everything that hangs from it.
    pub(super) unsafe fn write(&mut self, format: *const u8, from: *mut u8) -> Result {
        self.deeper()?;
        let outside = core::mem::take(&mut self.written);
        self.write_flat(format, from, false)?;
        let own = core::mem::replace(&mut self.written, outside);
        for one in own {
            self.write_deferred(one)?;
        }
        self.depth -= 1;
        Ok(())
    }

    unsafe fn write_type(&mut self, kind: Type, from: *mut u8) -> Result {
        match kind {
            Type::Empty => Ok(()),
            Type::Base(code) => self.write_base(code, from),
            Type::Complex(format) => self.write(format, from),
        }
    }

    unsafe fn write_deferred(&mut self, one: Deferred) -> Result {
        match one {
            Deferred::Pointee {
                format,
                target,
                memory,
            } => {
                let before = core::mem::replace(&mut self.message.memory, memory);
                self.write_type(pointee(format)?, target)?;
                self.message.memory = before;
                Ok(())
            }
            Deferred::Interface { object, id } => {
                let data = self.hooks.write_interface(object, &id)?;
                self.put_size(data.len() as u64)?;
                self.put_size(data.len() as u64)?;
                self.data.extend(data);
                Ok(())
            }
            Deferred::User { format, object } => {
                self.align_writing(8);
                self.write_user(format, object)
            }
        }
    }

    /// What a reference that is an argument points to: it goes without a number.
    pub(super) unsafe fn write_reference(&mut self, format: *const u8, place: *mut u8) -> Result {
        let target: *mut u8 = number(place, 0);
        if target.is_null() {
            return Err(error::NULL_REFERENCE);
        }
        self.write_type(pointee(format)?, target)
    }

    unsafe fn write_pointer(&mut self, format: *const u8, place: *mut u8) -> Result {
        let target: *mut u8 = number(place, 0);
        if target.is_null() {
            if *format == fc::RP {
                return Err(error::NULL_REFERENCE);
            }
            self.put(0);
            return Ok(());
        }
        if *format == fc::FP {
            if let Some((id, _)) = self.full.iter().find(|one| one.1 == target) {
                let id = *id;
                self.put(id);
                return Ok(());
            }
            let id = self.full.len() as u32 + 1;
            self.full.push((id, target));
            self.put(id);
        } else {
            // Any number: what matters is that it is not zero.
            let id = 0x2_0000 + self.data.len() as u32;
            self.put(id);
        }
        self.written.push(Deferred::Pointee {
            format,
            target,
            memory: self.message.memory,
        });
        Ok(())
    }

    unsafe fn write_user(&mut self, format: *const u8, object: *mut u8) -> Result {
        let functions = self.user_functions(format)?;
        let mut call = self.user_call(format);
        let start = self.data.len();
        let end = (functions.size)(&mut call.flags, start as u32, object) as usize;
        // It has to fit, also with what it adds to align: the address is as aligned as the place.
        self.data.resize(end.max(start) + 16, 0);
        let base = self.data.as_mut_ptr();
        let last = (functions.write)(&mut call.flags, base.add(start), object);
        let size = (last as usize).wrapping_sub(base as usize);
        if size < start || size > self.data.len() {
            return Err(error::BAD_STUB_DATA);
        }
        self.data.truncate(size);
        Ok(())
    }

    unsafe fn write_layout(
        &mut self,
        layout: *const u8,
        mut pointers: Option<*const u8>,
        from: *mut u8,
        is_hoisted: bool,
    ) -> Result {
        let mut members = Vec::new();
        self.layout(layout, |member, offset| {
            members.push((member, offset));
            Ok(())
        })?;
        for (member, offset) in members {
            let place = from.add(offset);
            match member {
                Member::Base(code) => self.write_base(code, place)?,
                Member::Inline(format) => self.write_pointer(format, place)?,
                Member::Pointer => {
                    let format = pointers.ok_or(error::CANNOT_SUPPORT)?;
                    self.write_pointer(format, place)?;
                    pointers = Some(format.add(4));
                }
                Member::Embedded(format) => {
                    let is_hoisted = is_hoisted && self.trailing(format)?.is_some();
                    self.write_flat(format, place, is_hoisted)?;
                }
            }
        }
        Ok(())
    }

    /// How many elements fit, which goes before the structure that has the array.
    unsafe fn write_conformance(&mut self, format: *const u8, from: *mut u8) -> Result {
        let count = match *format {
            fc::C_CSTRING | fc::C_WSTRING => self.text_sizes(format, from)?.0,
            _ => match self.array(format)?.conformance {
                Some(described) => self.correlate(described, from)?,
                None => return Ok(()),
            },
        };
        self.put_size(count)
    }

    unsafe fn write_array(&mut self, format: *const u8, from: *mut u8, is_hoisted: bool) -> Result {
        let array = self.array(format)?;
        let count = match array.conformance {
            Some(described) => self.correlate(described, from)?,
            None => array.count as u64,
        };
        if array.conformance.is_some() && !is_hoisted {
            self.put_size(count)?;
        }
        let (mut first, mut actual) = (0, count);
        if let Some(described) = array.variance {
            actual = self.correlate(described, from)?;
            first = u64::from(self.message.offset);
            if first.checked_add(actual).is_none_or(|end| end > count) {
                return Err(error::INVALID_BOUND);
            }
            self.put_size(first)?;
            self.put_size(actual)?;
        }
        if u32::try_from(actual).is_err() {
            return Err(error::INVALID_BOUND);
        }
        let (first, actual) = (first as usize, actual as usize);
        self.align_writing(usize::from(array.align) + 1);
        let from = from.add(first * array.element);
        match array.layout {
            None => self.copy(from, actual * array.element),
            Some(layout) => {
                for at in 0..actual {
                    self.write_layout(layout, None, from.add(at * array.element), false)?;
                }
            }
        }
        Ok(())
    }

    /// How many characters fit, and how many there are with the null.
    unsafe fn text_sizes(&mut self, format: *const u8, from: *mut u8) -> Result<(u64, u64)> {
        let length = match width(*format) {
            1 => (0..).take_while(|&at| *from.add(at) != 0).count(),
            _ => (0..)
                .take_while(|&at| number::<u16>(from, at * 2) != 0)
                .count(),
        } as u64
            + 1;
        let most = match *format {
            fc::CSTRING | fc::WSTRING => number::<u16>(format, 2).into(),
            _ if *format.add(1) == fc::STRING_SIZED => self.correlate(format.add(2), from)?,
            _ => length,
        };
        match length <= most {
            true => Ok((most, length)),
            false => Err(error::INVALID_BOUND),
        }
    }

    unsafe fn write_text(&mut self, format: *const u8, from: *mut u8, is_hoisted: bool) -> Result {
        let (most, length) = self.text_sizes(format, from)?;
        if matches!(*format, fc::C_CSTRING | fc::C_WSTRING) && !is_hoisted {
            self.put_size(most)?;
        }
        self.put(0);
        self.put_size(length)?;
        self.copy(from, length as usize * width(*format));
        Ok(())
    }

    /// Without what the pointers point to, which is left for later. `is_hoisted` says that the size
    /// of the array at its end has already been written.
    unsafe fn write_flat(&mut self, format: *const u8, from: *mut u8, is_hoisted: bool) -> Result {
        let code = *format;
        if base(code).is_some() {
            return self.write_base(code, from);
        }
        if is_pointer(code) {
            return self.write_pointer(format, from);
        }
        match code {
            fc::STRUCT | fc::CSTRUCT | fc::CVSTRUCT | fc::BOGUS_STRUCT | fc::HARD_STRUCT => {
                self.deeper()?;
                let before = core::mem::replace(&mut self.message.memory, from);
                self.write_structure(format, from, is_hoisted)?;
                self.message.memory = before;
                self.depth -= 1;
            }
            fc::CARRAY..=fc::BOGUS_ARRAY => self.write_array(format, from, is_hoisted)?,
            fc::C_CSTRING | fc::C_WSTRING | fc::CSTRING | fc::WSTRING => {
                self.write_text(format, from, is_hoisted)?;
            }
            fc::ENCAPSULATED_UNION => {
                let kind = *format.add(1) & 0x0F;
                let inside = from.add((*format.add(1) >> 4).into());
                let tag = read_integer(kind, from).ok_or(error::CANNOT_SUPPORT)?;
                self.write_base(kind, from)?;
                self.write_case(format, tag, inside)?;
            }
            fc::UNION => {
                let kind = *format.add(1);
                let tag = self.correlate(format.add(2), from)? as i64;
                // It is written with the size that the union says, not with that of the argument.
                let bytes = tag.to_le_bytes();
                self.write_base(kind, bytes.as_ptr())?;
                self.write_case(format, tag, from)?;
            }
            fc::RANGE => {
                let kind = *format.add(1) & 0x0F;
                in_range(
                    format,
                    read_integer(kind, from).ok_or(error::CANNOT_SUPPORT)?,
                )?;
                self.write_base(kind, from)?;
            }
            fc::INTERFACE => {
                let object: u64 = number(from, 0);
                if object == 0 {
                    self.put(0);
                } else {
                    let id = self.interface_id(format, from)?;
                    self.put(0x2_0000 + self.data.len() as u32);
                    self.written.push(Deferred::Interface { object, id });
                }
            }
            fc::USER_MARSHAL => {
                let flags = *format.add(1);
                if flags & (user::AS_UNIQUE | user::AS_REFERENCE) != 0 {
                    self.put(user::MARK);
                    self.written.push(Deferred::User {
                        format,
                        object: from,
                    });
                } else {
                    self.align_writing(usize::from(flags & 0x0F) + 1);
                    self.write_user(format, from)?;
                }
            }
            fc::TRANSMIT_AS | fc::REPRESENT_AS => {
                let functions = self.xmit_functions(format)?;
                let to = follow(format, 8).ok_or(error::CANNOT_SUPPORT)?;
                self.message.presented = from;
                self.message.transmitted = core::ptr::null_mut();
                (functions.to_transmitted)(&mut self.message);
                let transmitted = self.message.transmitted;
                // What hangs from it has to be written before it is freed.
                let result = self.write(to, transmitted);
                self.message.transmitted = transmitted;
                (functions.free_transmitted)(&mut self.message);
                result?;
            }
            _ => return Err(error::CANNOT_SUPPORT),
        }
        Ok(())
    }

    unsafe fn write_case(&mut self, format: *const u8, tag: i64, from: *mut u8) -> Result {
        let (cases, _) = self.cases(format)?;
        self.align_writing(usize::from(number::<u16>(cases, 0) >> 12) + 1);
        match self.case(cases, tag)? {
            Type::Empty => Ok(()),
            Type::Base(code) => self.write_base(code, from),
            Type::Complex(format) => self.write_flat(format, from, false),
        }
    }

    unsafe fn write_structure(
        &mut self,
        format: *const u8,
        from: *mut u8,
        is_hoisted: bool,
    ) -> Result {
        let size: usize = number::<u16>(format, 2).into();
        let trailing = self.trailing(format)?;
        if let Some((array, offset)) = trailing
            && !is_hoisted
        {
            self.write_conformance(array, from.add(offset))?;
        }
        self.align_writing(usize::from(*format.add(1)) + 1);
        match *format {
            fc::BOGUS_STRUCT => {
                self.write_layout(format.add(8), follow(format, 6), from, trailing.is_some())?;
                // If it is of its last member, that one has written it.
                if let Some(array) = follow(format, 4)
                    && self
                        .last_member(format)?
                        .0
                        .is_none_or(|last| self.trailing(last.0).is_ok_and(|found| found.is_none()))
                {
                    self.write_tail(array, from.add(size))?;
                }
            }
            fc::HARD_STRUCT => {
                let hard = Hard::read(format);
                match hard.small {
                    Some(at) => {
                        self.copy(from, at);
                        self.write_base(fc::ENUM16, from.add(at))?;
                        let rest = at + 4;
                        self.copy(from.add(rest), hard.copied.saturating_sub(at + 2));
                    }
                    None => self.copy(from, hard.copied),
                }
                if let Some(format) = hard.union {
                    self.write_flat(format, from.add(hard.copied + hard.grows), false)?;
                }
            }
            code => {
                self.copy(from, size);
                if code != fc::STRUCT {
                    let array = follow(format, 4).ok_or(error::CANNOT_SUPPORT)?;
                    self.write_tail(array, from.add(size))?;
                }
            }
        }
        Ok(())
    }

    unsafe fn write_tail(&mut self, array: *const u8, from: *mut u8) -> Result {
        match *array {
            fc::C_CSTRING | fc::C_WSTRING => self.write_text(array, from, true),
            _ => self.write_array(array, from, true),
        }
    }
}

/// A structure that is almost the same in memory and in the message: it may have a small
/// enumeration, which grows two bytes, and end in a union.
pub(super) struct Hard {
    pub small: Option<usize>,
    /// How much is copied, counted in the message.
    pub copied: usize,
    /// What the memory has more than the message, up to the union.
    pub grows: usize,
    pub union: Option<*const u8>,
}

impl Hard {
    /// After the size there are eight bytes for old systems.
    pub unsafe fn read(format: *const u8) -> Self {
        let small: i16 = number(format, 12);
        let small = usize::try_from(small).ok();
        Self {
            small,
            copied: number::<u16>(format, 14).into(),
            grows: usize::from(number::<u16>(format, 16)) + if small.is_some() { 2 } else { 0 },
            union: follow(format, 18),
        }
    }
}

pub(super) unsafe fn in_range(format: *const u8, value: i64) -> Result {
    let (low, high): (u32, u32) = (number(format, 2), number(format, 6));
    let is_signed = matches!(*format.add(1) & 0x0F, 3 | fc::SHORT | fc::LONG);
    let is_good = match is_signed {
        true => (low as i32 as i64..=high as i32 as i64).contains(&value),
        false => (i64::from(low)..=i64::from(high)).contains(&value),
    };
    is_good.then_some(()).ok_or(error::INVALID_BOUND)
}
