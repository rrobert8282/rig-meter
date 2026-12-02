// @generated automatically by Diesel CLI.

diesel::table! {
    metrics (id) {
        id -> Integer,
        key -> Text,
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

diesel::joinable!(samples -> metrics (metric_id));
diesel::joinable!(samples_1h -> metrics (metric_id));
diesel::joinable!(samples_1m -> metrics (metric_id));

diesel::allow_tables_to_appear_in_same_query!(metrics, samples, samples_1h, samples_1m,);
