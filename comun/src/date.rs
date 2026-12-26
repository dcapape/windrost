//! Fechas y horas de Windows: intervalos de 100 ns desde el 1 de enero de 1601.

pub const UNITS_PER_SECOND: i64 = 10_000_000;
pub const UNITS_PER_DAY: i64 = 86_400 * UNITS_PER_SECOND;
/// Días entre el 1 de enero de 1601 y el de 1970.
const DAYS_TO_1970: i64 = 134_774;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

// Conversión entre fechas y días con años que empiezan en marzo: así el día
// bisiesto queda al final.
impl Date {
    pub fn to_units(self) -> i64 {
        let year = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((self.month + 9) % 12) + 2) / 5 + self.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468 + DAYS_TO_1970;
        let seconds = days * 86_400 + self.hour * 3600 + self.minute * 60 + self.second;
        seconds * UNITS_PER_SECOND
    }

    pub fn from_units(units: i64) -> Self {
        let seconds = units.div_euclid(UNITS_PER_SECOND);
        let days = seconds.div_euclid(86_400) - DAYS_TO_1970 + 719_468;
        let rest = seconds.rem_euclid(86_400);
        let era = days.div_euclid(146_097);
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted = (5 * day_of_year + 2) / 153;
        let month = (shifted + 2) % 12 + 1;
        Self {
            year: era * 400 + year_of_era + (month <= 2) as i64,
            month,
            day: day_of_year - (153 * shifted + 2) / 5 + 1,
            hour: rest / 3600,
            minute: rest / 60 % 60,
            second: rest % 60,
        }
    }
}
