//! Standalone names for the app's language choices. Sunday comes first.
//! These are plain labels, separate from operator button translations.
use chrono::{Datelike, NaiveDate};

fn names(selected: impl Fn(&str) -> bool) -> &'static str {
    LABELS
        .iter()
        .find(|(code, _)| selected(code))
        .unwrap_or(&LABELS[0])
        .1
}
pub(super) fn label(date: NaiveDate, month: bool) -> String {
    let index = if month {
        7 + date.month0()
    } else {
        date.weekday().num_days_from_sunday()
    };
    names(crate::locale::selected)
        .split('|')
        .nth(index as usize)
        .unwrap_or_default()
        .to_owned()
}

#[rustfmt::skip]
const LABELS: &[(&str, &str)] = &[
    ("en", "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|January|February|March|April|May|June|July|August|September|October|November|December"),
    ("en_GB", "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|January|February|March|April|May|June|July|August|September|October|November|December"),
    ("en_ZM", "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|January|February|March|April|May|June|July|August|September|October|November|December"),
    ("no", "Søndag|Mandag|Tirsdag|Onsdag|Torsdag|Fredag|Lørdag|Januar|Februar|Mars|April|Mai|Juni|Juli|August|September|Oktober|November|Desember"),
    ("sk", "Nedeľa|Pondelok|Utorok|Streda|Štvrtok|Piatok|Sobota|Január|Február|Marec|Apríl|Máj|Jún|Júl|August|September|Október|November|December"),
    ("es", "Domingo|Lunes|Martes|Miércoles|Jueves|Viernes|Sábado|Enero|Febrero|Marzo|Abril|Mayo|Junio|Julio|Agosto|Septiembre|Octubre|Noviembre|Diciembre"),
    ("pt_BR", "Domingo|Segunda-feira|Terça-feira|Quarta-feira|Quinta-feira|Sexta-feira|Sábado|Janeiro|Fevereiro|Março|Abril|Maio|Junho|Julho|Agosto|Setembro|Outubro|Novembro|Dezembro"),
    ("de", "Sonntag|Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember"),
    ("it", "Domenica|Lunedì|Martedì|Mercoledì|Giovedì|Venerdì|Sabato|Gennaio|Febbraio|Marzo|Aprile|Maggio|Giugno|Luglio|Agosto|Settembre|Ottobre|Novembre|Dicembre"),
    ("pl", "Niedziela|Poniedziałek|Wtorek|Środa|Czwartek|Piątek|Sobota|Styczeń|Luty|Marzec|Kwiecień|Maj|Czerwiec|Lipiec|Sierpień|Wrzesień|Październik|Listopad|Grudzień"),
    ("hu", "Vasárnap|Hétfő|Kedd|Szerda|Csütörtök|Péntek|Szombat|Január|Február|Március|Április|Május|Június|Július|Augusztus|Szeptember|Október|November|December"),
    ("sr", "Недеља|Понедељак|Уторак|Среда|Четвртак|Петак|Субота|Јануар|Фебруар|Март|Април|Мај|Јун|Јул|Август|Септембар|Октобар|Новембар|Децембар"),
    ("sl", "Nedelja|Ponedeljek|Torek|Sreda|Četrtek|Petek|Sobota|Januar|Februar|Marec|April|Maj|Junij|Julij|Avgust|September|Oktober|November|December"),
    ("ua", "Неділя|Понеділок|Вівторок|Середа|Четвер|Пʼятниця|Субота|Січень|Лютий|Березень|Квітень|Травень|Червень|Липень|Серпень|Вересень|Жовтень|Листопад|Грудень"),
    ("tr", "Pazar|Pazartesi|Salı|Çarşamba|Perşembe|Cuma|Cumartesi|Ocak|Şubat|Mart|Nisan|Mayıs|Haziran|Temmuz|Ağustos|Eylül|Ekim|Kasım|Aralık"),
    ("fr_FR", "Dimanche|Lundi|Mardi|Mercredi|Jeudi|Vendredi|Samedi|Janvier|Février|Mars|Avril|Mai|Juin|Juillet|Août|Septembre|Octobre|Novembre|Décembre"),
    ("ru", "Воскресенье|Понедельник|Вторник|Среда|Четверг|Пятница|Суббота|Январь|Февраль|Март|Апрель|Май|Июнь|Июль|Август|Сентябрь|Октябрь|Ноябрь|Декабрь"),
    ("ko", "일요일|월요일|화요일|수요일|목요일|금요일|토요일|1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월"),
    ("nl", "Zondag|Maandag|Dinsdag|Woensdag|Donderdag|Vrijdag|Zaterdag|Januari|Februari|Maart|April|Mei|Juni|Juli|Augustus|September|Oktober|November|December"),
    ("zh_CN", "星期日|星期一|星期二|星期三|星期四|星期五|星期六|一月|二月|三月|四月|五月|六月|七月|八月|九月|十月|十一月|十二月"),
    ("ro", "Duminică|Luni|Marți|Miercuri|Joi|Vineri|Sâmbătă|Ianuarie|Februarie|Martie|Aprilie|Mai|Iunie|Iulie|August|Septembrie|Octombrie|Noiembrie|Decembrie"),
    ("cs_CZ", "Neděle|Pondělí|Úterý|Středa|Čtvrtek|Pátek|Sobota|Leden|Únor|Březen|Duben|Květen|Červen|Červenec|Srpen|Září|Říjen|Listopad|Prosinec"),
    ("fi", "Sunnuntai|Maanantai|Tiistai|Keskiviikko|Torstai|Perjantai|Lauantai|Tammikuu|Helmikuu|Maaliskuu|Huhtikuu|Toukokuu|Kesäkuu|Heinäkuu|Elokuu|Syyskuu|Lokakuu|Marraskuu|Joulukuu"),
    ("ar", "الأحد|الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر"),
    ("lt", "Sekmadienis|Pirmadienis|Antradienis|Trečiadienis|Ketvirtadienis|Penktadienis|Šeštadienis|Sausis|Vasaris|Kovas|Balandis|Gegužė|Birželis|Liepa|Rugpjūtis|Rugsėjis|Spalis|Lapkritis|Gruodis"),
    ("pt_PT", "Domingo|Segunda-feira|Terça-feira|Quarta-feira|Quinta-feira|Sexta-feira|Sábado|Janeiro|Fevereiro|Março|Abril|Maio|Junho|Julho|Agosto|Setembro|Outubro|Novembro|Dezembro"),
    ("ja", "日曜日|月曜日|火曜日|水曜日|木曜日|金曜日|土曜日|1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月"),
    ("sv", "Söndag|Måndag|Tisdag|Onsdag|Torsdag|Fredag|Lördag|Januari|Februari|Mars|April|Maj|Juni|Juli|Augusti|September|Oktober|November|December"),
    ("zh_TW", "星期日|星期一|星期二|星期三|星期四|星期五|星期六|1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月"),
    ("vi", "Chủ Nhật|Thứ Hai|Thứ Ba|Thứ Tư|Thứ Năm|Thứ Sáu|Thứ Bảy|Tháng 1|Tháng 2|Tháng 3|Tháng 4|Tháng 5|Tháng 6|Tháng 7|Tháng 8|Tháng 9|Tháng 10|Tháng 11|Tháng 12"),
    ("id_ID", "Minggu|Senin|Selasa|Rabu|Kamis|Jumat|Sabtu|Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_choices_have_complete_standalone_names() {
        for (code, _) in crate::locale::choices() {
            assert!(LABELS.iter().any(|(c, _)| *c == code.as_str()), "{code}");
            let set = names(|c| c == code.as_str());
            assert_eq!(
                set.split('|').filter(|s| !s.is_empty()).count(),
                19,
                "{code}"
            );
        }
        assert_eq!(names(|c| c == "fr_FR").split('|').nth(8), Some("Février"));
        assert_eq!(names(|c| c == "vi").split('|').nth(1), Some("Thứ Hai"));
        assert_eq!(names(|c| c == "ua").split('|').next(), Some("Неділя"));
        assert_eq!(names(|_| false).split('|').next(), Some("Sunday"));
    }
}
