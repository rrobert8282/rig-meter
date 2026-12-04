#[cfg(test)]
mod format_test {
    use rig_meter::format;
    use rig_meter::status::{Level, level};

    #[test]
    fn test_format_short() {
        assert_eq!(format::short(0.0), "0");
        assert_eq!(format::short(999.0), "999");
        assert_eq!(format::short(999.4), "999");
        assert_eq!(format::short(999.6), "1.0k");
        assert_eq!(format::short(1000.0), "1.0k");
        assert_eq!(format::short(12_400.0), "12.4k");
        assert_eq!(format::short(999_960.0), "1.0M");
        assert_eq!(format::short(1_200_000.0), "1.2M");
        assert_eq!(format::short(3_400_000_000.0), "3.4B");
    }

    #[test]
    fn test_format_negative_zero() {
        // Summing nothing gives -0.0.
        let nothing: f64 = std::iter::empty::<f64>().sum();
        assert_eq!(format::kwh(nothing), "0.000 kWh");
        assert_eq!(format::money(nothing, "USD"), "0.00 USD");
        assert_eq!(format::bytes(nothing), "0 B");
    }

    #[test]
    fn test_format_bytes() {
        assert_eq!(format::bytes(0.0), "0 B");
        assert_eq!(format::bytes(512.0), "512 B");
        assert_eq!(format::bytes(1023.0), "1023 B");
        assert_eq!(format::bytes(1023.6), "1.0 KB");
        assert_eq!(format::bytes(1024.0), "1.0 KB");
        assert_eq!(format::bytes(1536.0), "1.5 KB");
        assert_eq!(format::bytes(1_048_550.0), "1.0 MB");
        assert_eq!(format::bytes(3_221_225_472.0), "3.0 GB");
    }

    #[test]
    fn test_format_percent() {
        assert_eq!(format::percent(42.4), "42%");
        assert_eq!(format::percent(0.0), "0%");
    }

    #[test]
    fn test_format_megabytes_per_s() {
        assert_eq!(format::megabytes_per_s(1.26), "1.3 MB/s");
        assert_eq!(format::megabytes_per_s(0.0), "0.0 MB/s");
    }

    #[test]
    fn test_format_ms() {
        assert_eq!(format::ms(0.42), "0.4 ms");
        assert_eq!(format::ms(9.94), "9.9 ms");
        assert_eq!(format::ms(10.0), "10 ms");
        assert_eq!(format::ms(123.6), "124 ms");
    }

    #[test]
    fn test_format_mbit() {
        assert_eq!(format::mbit(0.0), "0 kbit/s");
        assert_eq!(format::mbit(0.5), "500 kbit/s");
        assert_eq!(format::mbit(1.0), "1.0 Mbit/s");
        assert_eq!(format::mbit(12.34), "12.3 Mbit/s");
    }

    #[test]
    fn test_format_duration() {
        assert_eq!(format::duration(0), "0m");
        assert_eq!(format::duration(59), "0m");
        assert_eq!(format::duration(60), "1m");
        assert_eq!(format::duration(3_660), "1h 1m");
        assert_eq!(format::duration(86_399), "23h 59m");
        assert_eq!(format::duration(90_000), "1d 1h");
    }

    #[test]
    fn test_level() {
        assert_eq!(level(79.9, 80.0, 90.0), Level::Ok);
        assert_eq!(level(80.0, 80.0, 90.0), Level::Warning);
        assert_eq!(level(89.9, 80.0, 90.0), Level::Warning);
        assert_eq!(level(90.0, 80.0, 90.0), Level::Critical);
        assert_eq!(level(150.0, 80.0, 90.0), Level::Critical);
    }
}
