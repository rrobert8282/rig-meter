// @generated automatically by Diesel CLI.

diesel::table! {
    events (id) {
        id -> Integer,
        ts -> BigInt,
        kind -> Text,
        subject -> Text,
        message -> Text,
    }
}

diesel::table! {
    metrics (id) {
        id -> Integer,
        key -> Text,
    }
}

diesel::table! {
    process_snaps (ts, name) {
        ts -> BigInt,
        name -> Text,
        count -> Integer,
        cpu_pct -> Double,
        mem_mb -> Double,
    }
}

diesel::table! {
    run_energy (record_id) {
        record_id -> Integer,
        gpu_wh -> Double,
    }
}

diesel::table! {
    samples (metric_id, ts) {
        metric_id -> Integer,
        ts -> BigInt,
        value -> Double,
    }
}

diesel::table! {
    samples_1h (metric_id, ts) {
        metric_id -> Integer,
        ts -> BigInt,
        min -> Double,
        avg -> Double,
        max -> Double,
    }
}

diesel::table! {
    samples_1m (metric_id, ts) {
        metric_id -> Integer,
        ts -> BigInt,
        min -> Double,
        avg -> Double,
        max -> Double,
    }
}

diesel::table! {
    source_offsets (path) {
        path -> Text,
        byte_offset -> BigInt,
    }
}

diesel::table! {
    speed_tests (id) {
        id -> Integer,
        ts -> BigInt,
        down_mbps -> Nullable<Double>,
        up_mbps -> Nullable<Double>,
        idle_ms -> Nullable<Double>,
        loaded_ms -> Nullable<Double>,
        server -> Nullable<Text>,
        error -> Nullable<Text>,
    }
}

diesel::table! {
    tool_calls (id) {
        id -> Text,
        record_id -> Integer,
        failed -> Bool,
    }
}

diesel::table! {
    usage_records (id) {
        id -> Integer,
        dedupe_key -> Text,
        ts -> BigInt,
        agent -> Text,
        project -> Text,
        session -> Nullable<Text>,
        model -> Text,
        tool -> Nullable<Text>,
        input -> BigInt,
        cache_write -> BigInt,
        cache_read -> BigInt,
        output -> BigInt,
        ok -> Nullable<Bool>,
        returned_chars -> BigInt,
        thinking -> BigInt,
        seconds -> BigInt,
    }
}

diesel::joinable!(run_energy -> usage_records (record_id));
diesel::joinable!(samples -> metrics (metric_id));
diesel::joinable!(samples_1h -> metrics (metric_id));
diesel::joinable!(samples_1m -> metrics (metric_id));
diesel::joinable!(tool_calls -> usage_records (record_id));

diesel::allow_tables_to_appear_in_same_query!(
    events,
    metrics,
    process_snaps,
    run_energy,
    samples,
    samples_1h,
    samples_1m,
    source_offsets,
    speed_tests,
    tool_calls,
    usage_records,
);
