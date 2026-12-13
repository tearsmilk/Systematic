//! Минимальный ПИСАТЕЛЬ NBT, достаточный для данных реестров/измерений 1.20.4.
//!
//! Читателя тут нет намеренно — шлюзу в лимбо нужно только СФОРМИРОВАТЬ `RegistryData` и текстовые
//! компоненты. Поддержаны теги: Byte, Short, Int, Long, Float, Double, ByteArray, String, List, Compound,
//! IntArray, LongArray (последний не обязателен по ТЗ, но тривиален и встречается в реестрах).
//!
//! Два корневых формата:
//! * **named** ([`write_named_compound`]) — классический: `0x0A` + `u16`-имя + содержимое + `0x00`.
//! * **network** ([`write_network_compound`]) — формат 1.20.2+: у корневого Compound НЕТ имени, сразу
//!   `0x0A` + содержимое + `0x00`.
//!
//! Строки NBT пишутся как `u16` (big-endian) длины в байтах + UTF-8. Для идентификаторов реестра (чистый
//! ASCII) это совпадает с «модифицированным UTF-8» Minecraft; суррогаты/нулевые байты мы не используем.

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_SHORT: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_FLOAT: u8 = 5;
const TAG_DOUBLE: u8 = 6;
const TAG_BYTE_ARRAY: u8 = 7;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;
const TAG_INT_ARRAY: u8 = 11;
const TAG_LONG_ARRAY: u8 = 12;

/// Значение NBT (дерево). Строится вручную, затем сериализуется одним из `write_*`.
#[derive(Clone, Debug, PartialEq)]
pub enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    /// Список однотипных значений. Тип элемента берётся из первого; пустой список кодируется типом
    /// `TAG_End`, как того требует формат.
    List(Vec<Nbt>),
    /// Пары «имя → значение». Порядок сохраняется (детерминированная сериализация).
    Compound(Vec<(String, Nbt)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Nbt {
    fn tag_id(&self) -> u8 {
        match self {
            Nbt::Byte(_) => TAG_BYTE,
            Nbt::Short(_) => TAG_SHORT,
            Nbt::Int(_) => TAG_INT,
            Nbt::Long(_) => TAG_LONG,
            Nbt::Float(_) => TAG_FLOAT,
            Nbt::Double(_) => TAG_DOUBLE,
            Nbt::ByteArray(_) => TAG_BYTE_ARRAY,
            Nbt::String(_) => TAG_STRING,
            Nbt::List(_) => TAG_LIST,
            Nbt::Compound(_) => TAG_COMPOUND,
            Nbt::IntArray(_) => TAG_INT_ARRAY,
            Nbt::LongArray(_) => TAG_LONG_ARRAY,
        }
    }
}

fn write_nbt_string(buf: &mut Vec<u8>, s: &str) {
    // u16 длины в байтах + UTF-8. Длиннее 65535 байт не бывает у наших идентификаторов; на всякий случай
    // усекаем по символам, чтобы не разорвать UTF-8 (защита, а не ожидаемый путь).
    let bytes = s.as_bytes();
    let len = bytes.len().min(u16::MAX as usize);
    buf.extend_from_slice(&(len as u16).to_be_bytes());
    buf.extend_from_slice(&bytes[..len]);
}

/// Пишет только payload значения (без типа и имени).
fn write_payload(buf: &mut Vec<u8>, value: &Nbt) {
    match value {
        Nbt::Byte(v) => buf.push(*v as u8),
        Nbt::Short(v) => buf.extend_from_slice(&v.to_be_bytes()),
        Nbt::Int(v) => buf.extend_from_slice(&v.to_be_bytes()),
        Nbt::Long(v) => buf.extend_from_slice(&v.to_be_bytes()),
        Nbt::Float(v) => buf.extend_from_slice(&v.to_be_bytes()),
        Nbt::Double(v) => buf.extend_from_slice(&v.to_be_bytes()),
        Nbt::ByteArray(items) => {
            buf.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for &b in items {
                buf.push(b as u8);
            }
        }
        Nbt::String(s) => write_nbt_string(buf, s),
        Nbt::List(items) => {
            let elem_type = items.first().map(Nbt::tag_id).unwrap_or(TAG_END);
            buf.push(elem_type);
            buf.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                // Все элементы считаем одного типа (ответственность строителя); пишем их payload.
                write_payload(buf, item);
            }
        }
        Nbt::Compound(fields) => {
            for (name, child) in fields {
                buf.push(child.tag_id());
                write_nbt_string(buf, name);
                write_payload(buf, child);
            }
            buf.push(TAG_END);
        }
        Nbt::IntArray(items) => {
            buf.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for &v in items {
                buf.extend_from_slice(&v.to_be_bytes());
            }
        }
        Nbt::LongArray(items) => {
            buf.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for &v in items {
                buf.extend_from_slice(&v.to_be_bytes());
            }
        }
    }
}

/// Пишет корневой Compound в классическом (named) формате: `0x0A` + имя + содержимое + `0x00`.
pub fn write_named_compound(buf: &mut Vec<u8>, name: &str, fields: &[(String, Nbt)]) {
    buf.push(TAG_COMPOUND);
    write_nbt_string(buf, name);
    write_payload(buf, &Nbt::Compound(fields.to_vec()));
}

/// Пишет корневой Compound в сетевом (unnamed, 1.20.2+) формате: `0x0A` + содержимое + `0x00`.
pub fn write_network_compound(buf: &mut Vec<u8>, fields: &[(String, Nbt)]) {
    buf.push(TAG_COMPOUND);
    write_payload(buf, &Nbt::Compound(fields.to_vec()));
}

/// Удобный помощник: сетевой текстовый компонент вида `{ "text": <s> }` как NBT-байты.
///
/// В 1.20.2+ текстовые компоненты в игровых пакетах передаются как сетевой NBT, а не как JSON-строка.
pub fn text_component_network(text: &str) -> Vec<u8> {
    let mut buf = Vec::new();
    write_network_compound(
        &mut buf,
        &[("text".to_string(), Nbt::String(text.to_string()))],
    );
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_compound_known_bytes() {
        // Эталон из вики NBT: Compound "hello world" { String "name" = "Bananrama" }.
        let mut buf = Vec::new();
        write_named_compound(
            &mut buf,
            "hello world",
            &[("name".to_string(), Nbt::String("Bananrama".to_string()))],
        );
        let expected = vec![
            0x0a, // TAG_Compound
            0x00, 0x0b, // имя длиной 11
            b'h', b'e', b'l', b'l', b'o', b' ', b'w', b'o', b'r', b'l', b'd',
            0x08, // TAG_String
            0x00, 0x04, // имя длиной 4
            b'n', b'a', b'm', b'e', 0x00, 0x09, // значение длиной 9
            b'B', b'a', b'n', b'a', b'n', b'r', b'a', b'm', b'a', 0x00, // TAG_End корня
        ];
        assert_eq!(buf, expected);
    }

    #[test]
    fn network_compound_has_no_root_name() {
        let mut buf = Vec::new();
        write_network_compound(&mut buf, &[("a".to_string(), Nbt::Byte(1))]);
        // 0x0A, затем СРАЗУ поля (без u16-имени корня): TAG_Byte, имя "a", значение 1, TAG_End.
        assert_eq!(buf, vec![0x0a, 0x01, 0x00, 0x01, b'a', 0x01, 0x00]);
    }

    #[test]
    fn empty_list_uses_tag_end() {
        let mut buf = Vec::new();
        write_network_compound(&mut buf, &[("l".to_string(), Nbt::List(vec![]))]);
        // TAG_List "l": тип элемента TAG_End (0), длина 0.
        assert_eq!(
            buf,
            vec![
                0x0a, // корень
                0x09, 0x00, 0x01, b'l', // TAG_List, имя "l"
                0x00, // тип элемента = TAG_End
                0x00, 0x00, 0x00, 0x00, // длина 0
                0x00, // TAG_End корня
            ]
        );
    }

    #[test]
    fn list_of_compounds_and_ints() {
        let mut buf = Vec::new();
        write_network_compound(
            &mut buf,
            &[(
                "root".to_string(),
                Nbt::List(vec![
                    Nbt::Int(1),
                    Nbt::Int(258), // 0x00000102
                ]),
            )],
        );
        assert_eq!(
            buf,
            vec![
                0x0a, 0x09, 0x00, 0x04, b'r', b'o', b'o', b't', // TAG_List "root"
                0x03, // тип элемента = TAG_Int
                0x00, 0x00, 0x00, 0x02, // длина 2
                0x00, 0x00, 0x00, 0x01, // Int 1
                0x00, 0x00, 0x01, 0x02, // Int 258
                0x00, // TAG_End корня
            ]
        );
    }

    #[test]
    fn text_component_round_shape() {
        let bytes = text_component_network("hi");
        assert_eq!(
            bytes,
            vec![
                0x0a, // корень
                0x08, 0x00, 0x04, b't', b'e', b'x', b't', // TAG_String "text"
                0x00, 0x02, b'h', b'i', // значение "hi"
                0x00, // TAG_End
            ]
        );
    }

    #[test]
    fn int_array_bytes() {
        let mut buf = Vec::new();
        write_network_compound(&mut buf, &[("ia".to_string(), Nbt::IntArray(vec![1, -1]))]);
        assert_eq!(
            buf,
            vec![
                0x0a, 0x0b, 0x00, 0x02, b'i', b'a', // TAG_Int_Array "ia"
                0x00, 0x00, 0x00, 0x02, // длина 2
                0x00, 0x00, 0x00, 0x01, // 1
                0xff, 0xff, 0xff, 0xff, // -1
                0x00,
            ]
        );
    }
}
