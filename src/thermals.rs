//! The Thermals page's rows: every temperature sensor and fan LHM reports, grouped by hardware, with the minimum and
//! maximum over the live window.

use crate::collectors::lhm::SensorInfo;
use crate::live::Live;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// A group's title row; only `label` is set.
    pub header: bool,
    pub label: String,
    pub fan: bool,
    pub now: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Row {
    fn header(label: &str) -> Self {
        Self {
            header: true,
            label: label.to_owned(),
            fan: false,
            now: None,
            min: None,
            max: None,
        }
    }
}

/// Groups in the order LHM lists the hardware, temperatures before fans within a group.
pub fn rows(sensors: &[SensorInfo], live: &Live) -> Vec<Vec<Row>> {
    let mut groups: Vec<(&str, Vec<Row>)> = Vec::new();
    for sensor in sensors {
        let values = live.values(&sensor.key);
        let row = Row {
            header: false,
            label: sensor.label.clone(),
            fan: sensor.fan,
            now: live.latest(&sensor.key),
            min: values.iter().copied().reduce(f64::min),
            max: values.iter().copied().reduce(f64::max),
        };
        match groups
            .iter_mut()
            .find(|(hardware, _)| *hardware == sensor.hardware)
        {
            Some((_, rows)) => rows.push(row),
            None => groups.push((&sensor.hardware, vec![row])),
        }
    }
    groups
        .into_iter()
        .map(|(hardware, mut rows)| {
            rows.sort_by_key(|row| row.fan);
            std::iter::once(Row::header(hardware)).chain(rows).collect()
        })
        .collect()
}

/// Two columns of about the same height; a group never splits across them.
pub fn columns(groups: Vec<Vec<Row>>) -> (Vec<Row>, Vec<Row>) {
    let total: usize = groups.iter().map(Vec::len).sum();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    // Groups fill the left column, in order, while it stays within half; the rest go right.
    for group in groups {
        if right.is_empty() && (left.is_empty() || left.len() + group.len() <= total.div_ceil(2)) {
            left.extend(group);
        } else {
            right.extend(group);
        }
    }
    (left, right)
}
