//! The server reports Arrow type names like `Utf8View` or `Timestamp(µs)`.
//! People write SQL, so the UI shows the SQL name and keeps Arrow's in a tooltip.

pub fn sql_name(data_type: &str) -> String {
    let name = base(data_type);
    let simple = match name {
        "Boolean" => "boolean",
        "Int8" => "tinyint",
        "Int16" => "smallint",
        "Int32" => "int",
        "Int64" => "bigint",
        "UInt8" => "tinyint unsigned",
        "UInt16" => "smallint unsigned",
        "UInt32" => "int unsigned",
        "UInt64" => "bigint unsigned",
        "Float16" | "Float32" => "float",
        "Float64" => "double",
        "Utf8" | "LargeUtf8" | "Utf8View" => "string",
        "Binary" | "LargeBinary" | "BinaryView" | "FixedSizeBinary" => "binary",
        "Date32" | "Date64" => "date",
        "Time32" | "Time64" => "time",
        "Timestamp" => "timestamp",
        "Duration" => "duration",
        "Interval" => "interval",
        "List" | "LargeList" | "ListView" | "LargeListView" | "FixedSizeList" => "array",
        "Struct" => "struct",
        "Map" => "map",
        "Null" => "null",
        _ if name.starts_with("Decimal") => {
            return format!("decimal{}", data_type[name.len()..].replace(' ', ""));
        }
        "Dictionary" => {
            // Dictionary(Int32, Utf8) reads as its values.
            if let Some((_, values)) = data_type.rsplit_once(',') {
                return sql_name(values.trim().trim_end_matches(')'));
            }
            ""
        }
        _ => "",
    };
    if simple.is_empty() {
        data_type.to_lowercase()
    } else {
        simple.to_owned()
    }
}

pub fn is_numeric(data_type: &str) -> bool {
    is_float(data_type)
        || base(data_type).starts_with("Decimal")
        || matches!(
            base(data_type),
            "Int8" | "Int16" | "Int32" | "Int64" | "UInt8" | "UInt16" | "UInt32" | "UInt64"
        )
}

pub fn is_float(data_type: &str) -> bool {
    matches!(base(data_type), "Float16" | "Float32" | "Float64")
}

pub fn is_timestamp(data_type: &str) -> bool {
    base(data_type) == "Timestamp"
}

/// The type's name without its parameters.
fn base(data_type: &str) -> &str {
    data_type.split('(').next().unwrap_or(data_type).trim()
}

/// A float's value and the decimals it needs once noise from binary floats,
/// like the last digit of 1204.8100000000002, is dropped. None in exponent form.
fn needed(value: &str) -> Option<(f64, usize)> {
    if value.contains(['e', 'E']) {
        return None;
    }
    let number = value.parse::<f64>().ok().filter(|n| n.is_finite())?;
    let written = value
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    let shortest = (0..written)
        .find(|&d| {
            format!("{number:.d$}")
                .parse::<f64>()
                .is_ok_and(|rounded| (rounded - number).abs() <= number.abs() * 1e-12)
        })
        .unwrap_or(written);
    Some((number, shortest))
}

/// How many decimals a float column needs so its values line up, at most six.
pub fn decimals(values: impl Iterator<Item = String>) -> usize {
    values
        .filter_map(|value| needed(&value))
        .map(|(_, decimals)| decimals)
        .max()
        .unwrap_or(0)
        .min(6)
}

/// Writes the value with `decimals` decimals. Values that need more, or are in
/// exponent form, are left as they are so nothing real gets rounded.
pub fn pad(value: &str, decimals: usize) -> String {
    match needed(value) {
        Some((number, needs)) if needs <= decimals => format!("{number:.decimals$}"),
        _ => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_types_the_way_sql_does() {
        assert_eq!(sql_name("Int64"), "bigint");
        assert_eq!(sql_name("Utf8View"), "string");
        assert_eq!(sql_name("Timestamp(µs)"), "timestamp");
        assert_eq!(sql_name("Decimal128(20, 0)"), "decimal(20,0)");
        assert_eq!(sql_name("Dictionary(Int32, Utf8)"), "string");
        assert_eq!(sql_name("Float16"), "float");
    }

    #[test]
    fn lines_up_float_decimals() {
        let values = ["58.8", "198.44", "3.0", "1e-7"].map(String::from);
        assert_eq!(decimals(values.into_iter()), 2);
        assert_eq!(pad("58.8", 2), "58.80");
        assert_eq!(pad("3", 2), "3.00");
        assert_eq!(pad("1e-7", 2), "1e-7");
        assert_eq!(pad("1.23456789", 6), "1.23456789");
    }

    #[test]
    fn drops_float_noise() {
        let values = ["1204.8100000000002", "862.7299999999999", "1570.27"].map(String::from);
        assert_eq!(decimals(values.into_iter()), 2);
        assert_eq!(pad("1204.8100000000002", 2), "1204.81");
        assert_eq!(pad("862.7299999999999", 2), "862.73");
        assert_eq!(pad("0.30000000000000004", 1), "0.3");
    }
}
