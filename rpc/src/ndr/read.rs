//! Reading. Nothing of what comes is trusted: neither the sizes, nor that there is as much as they
//! say, nor that they agree with the other arguments.

use super::write::{Hard, in_range};
use super::*;

/// What has to be read after what has it.
pub(super) enum Deferred {
    Pointee {
        format: *const u8,
        place: *mut u8,
        id: u32,
        memory: *mut u8,
    },
    Interface {
        place: *mut u8,
        id: [u8; 16],
    },
    User {
        format: *const u8,
        object: *mut u8,
    },
}

impl Stub<'_> {
    pub(super) fn left(&self) -> usize {
        self.data.len() - self.at
    }

    fn align_reading(&mut self, to: usize) -> Result {
        let at = self.at.next_multiple_of(to);
        // At the end there may be nothing to align.
        self.at = at.min(self.data.len());
        Ok(())
    }

    fn take(&mut self, size: usize) -> Result<*const u8> {
        if size > self.left() {
            return Err(error::BAD_STUB_DATA);
        }
        let found = self.data[self.at..].as_ptr();
        self.at += size;
        Ok(found)
    }

    fn get(&mut self) -> Result<u32> {
        self.align_reading(4)?;
        let at = self.take(4)?;
        // SAFETY: there are four bytes.
        Ok(unsafe { number(at, 0) })
    }

    unsafe fn copy_to(&mut self, target: *mut u8, size: usize) -> Result {
        let from = self.take(size)?;
        target.copy_from_nonoverlapping(from, size);
        Ok(())
    }

    /// Memory of the program, with zeros: if the reading stops halfway, no pointer is left loose.
    unsafe fn allocate(&mut self, size: usize) -> Result<*mut u8> {
        const MOST: usize = i32::MAX as usize;
        let allocate = self.message.allocate.ok_or(error::CANNOT_SUPPORT)?;
        if size > MOST {
            return Err(error::BAD_STUB_DATA);
        }
        let block = allocate(size.max(1));
        if block.is_null() {
            return Err(error::OUT_OF_MEMORY);
        }
        block.write_bytes(0, size);
        self.allocated.push(block);
        Ok(block)
    }

    /// Everything that reading has allocated, when it has failed. What is in that memory cannot be
    /// used any more.
    pub(super) unsafe fn free_allocated(&mut self) {
        if let Some(free) = self.message.free {
            for block in self.allocated.drain(..) {
                free(block);
            }
        }
    }

    pub(super) unsafe fn read_base(&mut self, code: u8, to: *mut u8) -> Result {
        let (size, _) = base(code).ok_or(error::CANNOT_SUPPORT)?;
        self.align_reading(size)?;
        let from = self.take(size)?;
        match code {
            fc::ENUM16 => to
                .cast::<u32>()
                .write_unaligned(number::<u16>(from, 0).into()),
            fc::INT3264 => to
                .cast::<i64>()
                .write_unaligned(number::<i32>(from, 0).into()),
            fc::UINT3264 => to
                .cast::<u64>()
                .write_unaligned(number::<u32>(from, 0).into()),
            // It did not travel.
            fc::IGNORE => to.cast::<u64>().write_unaligned(0),
            _ => to.copy_from_nonoverlapping(from, size),
        }
        Ok(())
    }

    /// How much memory what comes now takes, without reading it yet.
    pub(super) unsafe fn measure(&mut self, format: *const u8) -> Result<usize> {
        let size = self.size(format)?;
        let (array, before) = match *format {
            fc::CARRAY | fc::CVARRAY | fc::BOGUS_ARRAY | fc::C_CSTRING | fc::C_WSTRING => {
                (format, 0)
            }
            _ => match self.trailing(format)? {
                Some(found) => found,
                None => return Ok(size),
            },
        };
        let element = match *array {
            fc::C_CSTRING | fc::C_WSTRING => width(*array),
            _ => {
                let parts = self.array(array)?;
                if parts.conformance.is_none() {
                    return Ok(size);
                }
                parts.element
            }
        };
        let at = self.at;
        let count = self.get()? as usize;
        self.at = at;
        let own = count.checked_mul(element).ok_or(error::BAD_STUB_DATA)?;
        // Aligned as the structure may be.
        Ok(size.max(before + own))
    }

    pub(super) unsafe fn read(&mut self, format: *const u8, to: *mut u8) -> Result {
        self.deeper()?;
        let outside = core::mem::take(&mut self.pending);
        self.read_flat(format, to, None)?;
        let own = core::mem::replace(&mut self.pending, outside);
        for one in own {
            self.read_deferred(one)?;
        }
        self.depth -= 1;
        Ok(())
    }

    /// What a pointer points to, in the memory that there was or in new one.
    unsafe fn read_pointee(&mut self, format: *const u8, place: *mut u8) -> Result<*mut u8> {
        let kind = pointee(format)?;
        let size = match kind {
            Type::Empty => 0,
            Type::Base(code) => base(code).ok_or(error::CANNOT_SUPPORT)?.1,
            Type::Complex(format) => self.measure(format)?,
        };
        let known: *mut u8 = number(place, 0);
        let target = match self.reuses && !known.is_null() {
            true => known,
            false => {
                let new = self.allocate(size)?;
                place.cast::<*mut u8>().write_unaligned(new);
                new
            }
        };
        match kind {
            Type::Empty => {}
            Type::Base(code) => self.read_base(code, target)?,
            Type::Complex(format) => self.read(format, target)?,
        }
        Ok(target)
    }

    unsafe fn read_deferred(&mut self, one: Deferred) -> Result {
        match one {
            Deferred::Pointee {
                format,
                place,
                id,
                memory,
            } => {
                let is_full = *format == fc::FP;
                if is_full && let Some(found) = self.full.iter().find(|one| one.0 == id) {
                    place.cast::<*mut u8>().write_unaligned(found.1);
                    return Ok(());
                }
                let before = core::mem::replace(&mut self.message.memory, memory);
                let target = self.read_pointee(format, place)?;
                self.message.memory = before;
                if is_full {
                    self.full.push((id, target));
                }
            }
            Deferred::Interface { place, id } => {
                let (most, size) = (self.get()?, self.get()?);
                if most != size {
                    return Err(error::BAD_STUB_DATA);
                }
                let from = self.take(size as usize)?;
                let data = core::slice::from_raw_parts(from, size as usize);
                let object = self.hooks.read_interface(data, &id)?;
                place.cast::<u64>().write_unaligned(object);
            }
            Deferred::User { format, object } => {
                self.align_reading(8)?;
                self.read_user(format, object)?;
            }
        }
        Ok(())
    }

    /// What a reference that is an argument points to. `target` is where, or a null to allocate it.
    pub(super) unsafe fn read_reference(&mut self, format: *const u8, place: *mut u8) -> Result {
        self.read_pointee(format, place).map(|_| ())
    }

    unsafe fn read_pointer(&mut self, format: *const u8, place: *mut u8) -> Result {
        let id = self.get()?;
        if id == 0 {
            if *format == fc::RP {
                return Err(error::NULL_REFERENCE);
            }
            place.cast::<u64>().write_unaligned(0);
            return Ok(());
        }
        self.pending.push(Deferred::Pointee {
            format,
            place,
            id,
            memory: self.message.memory,
        });
        Ok(())
    }

    unsafe fn read_user(&mut self, format: *const u8, object: *mut u8) -> Result {
        let functions = self.user_functions(format)?;
        let mut call = self.user_call(format);
        let at = self.at;
        let base = self.data.as_mut_ptr();
        // They know up to where they can read.
        self.message.buffer = [
            base.add(at),
            base,
            base.add(self.data.len()),
            core::ptr::null_mut(),
        ];
        self.message.buffer_length = self.data.len() as u32;
        let last = (functions.read)(&mut call.flags, base.add(at), object);
        let size = (last as usize).wrapping_sub(base as usize);
        if size < at || size > self.data.len() {
            return Err(error::BAD_STUB_DATA);
        }
        self.at = size;
        Ok(())
    }

    unsafe fn check(&mut self, format: *const u8, object: *const u8, value: u64) {
        /// What MIDL could not prove that can be looked at.
        const DO_NOT: u16 = 8;
        if self.correlation >= 6 && number::<u16>(format, 4) & DO_NOT != 0 {
            return;
        }
        self.checks.push(Check {
            format,
            object,
            memory: self.message.memory,
            value,
        });
    }

    /// Whether the sizes that came are the ones that the other arguments say. It can only be known
    /// when all of them have been read.
    pub(super) unsafe fn verify(&mut self) -> Result {
        for check in core::mem::take(&mut self.checks) {
            self.message.memory = check.memory;
            let expected = self.correlate(check.format, check.object)?;
            // In the message they are of 32 bits.
            if expected as u32 != check.value as u32 {
                return Err(error::BAD_STUB_DATA);
            }
            self.ranges(check.format, expected)?;
        }
        self.message.memory = core::ptr::null_mut();
        Ok(())
    }

    /// The limits that the size itself has.
    unsafe fn ranges(&self, format: *const u8, value: u64) -> Result {
        if self.correlation < 16 {
            return Ok(());
        }
        let (kind, low, high): (u8, u32, u32) =
            (*format.add(6), number(format, 8), number(format, 12));
        match kind == fc::RANGE && !(u64::from(low)..=u64::from(high)).contains(&value) {
            true => Err(error::INVALID_BOUND),
            false => Ok(()),
        }
    }

    unsafe fn read_layout(
        &mut self,
        layout: *const u8,
        mut pointers: Option<*const u8>,
        to: *mut u8,
        hoisted: Option<u32>,
    ) -> Result {
        let mut members = Vec::new();
        self.layout(layout, |member, offset| {
            members.push((member, offset));
            Ok(())
        })?;
        for (member, offset) in members {
            let place = to.add(offset);
            match member {
                Member::Base(code) => self.read_base(code, place)?,
                Member::Inline(format) => self.read_pointer(format, place)?,
                Member::Pointer => {
                    let format = pointers.ok_or(error::CANNOT_SUPPORT)?;
                    self.read_pointer(format, place)?;
                    pointers = Some(format.add(4));
                }
                Member::Embedded(format) => {
                    let own = match self.trailing(format)? {
                        Some(_) => hoisted,
                        None => None,
                    };
                    self.read_flat(format, place, own)?;
                }
            }
        }
        Ok(())
    }

    unsafe fn read_array(
        &mut self,
        format: *const u8,
        to: *mut u8,
        hoisted: Option<u32>,
    ) -> Result {
        let array = self.array(format)?;
        let count = match (array.conformance, hoisted) {
            (None, _) => array.count as u64,
            (Some(_), Some(count)) => count.into(),
            (Some(_), None) => self.get()?.into(),
        };
        if let Some(described) = array.conformance {
            self.check(described, to, count);
        }
        let (mut first, mut actual) = (0, count);
        if let Some(described) = array.variance {
            (first, actual) = (self.get()?.into(), self.get()?.into());
            if first + actual > count {
                return Err(error::BAD_STUB_DATA);
            }
            self.check(described, to, actual);
        }
        let (first, actual) = (first as usize, actual as usize);
        self.align_reading(usize::from(array.align) + 1)?;
        let to = to.add(first * array.element);
        match array.layout {
            None => {
                let size = actual.checked_mul(array.element);
                self.copy_to(to, size.ok_or(error::BAD_STUB_DATA)?)
            }
            Some(layout) => {
                // Each one has something in the message.
                if actual > self.left() {
                    return Err(error::BAD_STUB_DATA);
                }
                for at in 0..actual {
                    self.read_layout(layout, None, to.add(at * array.element), None)?;
                }
                Ok(())
            }
        }
    }

    unsafe fn read_text(&mut self, format: *const u8, to: *mut u8, hoisted: Option<u32>) -> Result {
        let most = match (*format, hoisted) {
            (fc::CSTRING | fc::WSTRING, _) => number::<u16>(format, 2).into(),
            (_, Some(count)) => count,
            _ => self.get()?,
        };
        if matches!(*format, fc::C_CSTRING | fc::C_WSTRING) && *format.add(1) == fc::STRING_SIZED {
            self.check(format.add(2), to, most.into());
        }
        let (first, actual) = (self.get()?, self.get()?);
        if first != 0 || actual > most || actual == 0 {
            return Err(error::BAD_STUB_DATA);
        }
        let width = width(*format);
        let size = (actual as usize).checked_mul(width);
        let size = size.ok_or(error::BAD_STUB_DATA)?;
        self.copy_to(to, size)?;
        // The program will look for it.
        let last = core::slice::from_raw_parts(to.add(size - width), width);
        match last.iter().all(|&byte| byte == 0) {
            true => Ok(()),
            false => Err(error::BAD_STUB_DATA),
        }
    }

    /// `hoisted` is the size of the array at its end, if it has already been read.
    unsafe fn read_flat(&mut self, format: *const u8, to: *mut u8, hoisted: Option<u32>) -> Result {
        let code = *format;
        if base(code).is_some() {
            return self.read_base(code, to);
        }
        if is_pointer(code) {
            return self.read_pointer(format, to);
        }
        match code {
            fc::STRUCT | fc::CSTRUCT | fc::CVSTRUCT | fc::BOGUS_STRUCT | fc::HARD_STRUCT => {
                self.deeper()?;
                let before = core::mem::replace(&mut self.message.memory, to);
                self.read_structure(format, to, hoisted)?;
                self.message.memory = before;
                self.depth -= 1;
            }
            fc::CARRAY..=fc::BOGUS_ARRAY => self.read_array(format, to, hoisted)?,
            fc::C_CSTRING | fc::C_WSTRING | fc::CSTRING | fc::WSTRING => {
                self.read_text(format, to, hoisted)?;
            }
            fc::ENCAPSULATED_UNION => {
                let kind = *format.add(1) & 0x0F;
                self.read_base(kind, to)?;
                let tag = read_integer(kind, to).ok_or(error::CANNOT_SUPPORT)?;
                let inside = to.add((*format.add(1) >> 4).into());
                self.read_case(format, tag, inside)?;
            }
            fc::UNION => {
                let kind = *format.add(1);
                let mut bytes = [0u8; 8];
                self.read_base(kind, bytes.as_mut_ptr())?;
                let tag = read_integer(kind, bytes.as_ptr()).ok_or(error::CANNOT_SUPPORT)?;
                self.check(format.add(2), to, tag as u64);
                self.read_case(format, tag, to)?;
            }
            fc::RANGE => {
                let kind = *format.add(1) & 0x0F;
                self.read_base(kind, to)?;
                in_range(format, read_integer(kind, to).ok_or(error::CANNOT_SUPPORT)?)?;
            }
            fc::INTERFACE => {
                to.cast::<u64>().write_unaligned(0);
                if self.get()? != 0 {
                    let id = self.interface_id(format, to)?;
                    self.pending.push(Deferred::Interface { place: to, id });
                }
            }
            fc::USER_MARSHAL => {
                let flags = *format.add(1);
                if flags & (user::AS_UNIQUE | user::AS_REFERENCE) != 0 {
                    if self.get()? != 0 {
                        self.pending.push(Deferred::User { format, object: to });
                    }
                } else {
                    self.align_reading(usize::from(flags & 0x0F) + 1)?;
                    self.read_user(format, to)?;
                }
            }
            fc::TRANSMIT_AS | fc::REPRESENT_AS => {
                let functions = self.xmit_functions(format)?;
                let inside = follow(format, 8).ok_or(error::CANNOT_SUPPORT)?;
                // It only lasts until it is turned into the other one.
                let size = self.measure(inside)?;
                let mut block = Vec::<u64>::new();
                block
                    .try_reserve_exact(size / 8 + 1)
                    .map_err(|_| error::OUT_OF_MEMORY)?;
                block.resize(size / 8 + 1, 0);
                let transmitted = block.as_mut_ptr().cast::<u8>();
                // So do the sizes that are in it.
                let (outside, memory) = (core::mem::take(&mut self.checks), self.message.memory);
                self.read(inside, transmitted)?;
                self.verify()?;
                (self.checks, self.message.memory) = (outside, memory);
                self.message.presented = to;
                self.message.transmitted = transmitted;
                (functions.from_transmitted)(&mut self.message);
                self.free(inside, transmitted);
            }
            _ => return Err(error::CANNOT_SUPPORT),
        }
        Ok(())
    }

    unsafe fn read_case(&mut self, format: *const u8, tag: i64, to: *mut u8) -> Result {
        let (cases, _) = self.cases(format)?;
        self.align_reading(usize::from(number::<u16>(cases, 0) >> 12) + 1)?;
        match self.case(cases, tag)? {
            Type::Empty => Ok(()),
            Type::Base(code) => self.read_base(code, to),
            Type::Complex(format) => self.read_flat(format, to, None),
        }
    }

    unsafe fn read_structure(
        &mut self,
        format: *const u8,
        to: *mut u8,
        hoisted: Option<u32>,
    ) -> Result {
        let size: usize = number::<u16>(format, 2).into();
        let mut count = hoisted;
        if let (Some((array, _)), None) = (self.trailing(format)?, hoisted) {
            let is_text = matches!(*array, fc::C_CSTRING | fc::C_WSTRING);
            if is_text || self.array(array)?.conformance.is_some() {
                count = Some(self.get()?);
            }
        }
        self.align_reading(usize::from(*format.add(1)) + 1)?;
        match *format {
            fc::BOGUS_STRUCT => {
                self.read_layout(format.add(8), follow(format, 6), to, count)?;
                if let Some(array) = follow(format, 4)
                    && self
                        .last_member(format)?
                        .0
                        .is_none_or(|last| self.trailing(last.0).is_ok_and(|found| found.is_none()))
                {
                    self.read_tail(array, to.add(size), count)?;
                }
            }
            fc::HARD_STRUCT => {
                let hard = Hard::read(format);
                match hard.small {
                    Some(at) => {
                        self.copy_to(to, at)?;
                        self.read_base(fc::ENUM16, to.add(at))?;
                        let rest = hard.copied.saturating_sub(at + 2);
                        self.copy_to(to.add(at + 4), rest)?;
                    }
                    None => self.copy_to(to, hard.copied)?,
                }
                if let Some(format) = hard.union {
                    self.read_flat(format, to.add(hard.copied + hard.grows), None)?;
                }
            }
            code => {
                self.copy_to(to, size)?;
                if code != fc::STRUCT {
                    let array = follow(format, 4).ok_or(error::CANNOT_SUPPORT)?;
                    self.read_tail(array, to.add(size), count)?;
                }
            }
        }
        Ok(())
    }

    unsafe fn read_tail(&mut self, array: *const u8, to: *mut u8, count: Option<u32>) -> Result {
        match *array {
            fc::C_CSTRING | fc::C_WSTRING => self.read_text(array, to, count),
            _ => self.read_array(array, to, count),
        }
    }
}
