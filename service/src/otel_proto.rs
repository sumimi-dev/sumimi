//! The **OTLP protobuf encoding** — the wire a collector speaks by default.
//!
//! ⇒ ⇒ **The JSON encoding was a choice, not the standard's only form** ⇒ ⇒
//! — the standard says a payload is protobuf **or** JSON ⇒ ⇒ ⇒ — and the
//! collector's default exporter is protobuf ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
//! ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The decoder is written here, not taken from a crate** ⇒ ⇒ — the
//! wire format is small (five kinds of field) ⇒ ⇒ ⇒ — and a dependency
//! would cost more in the binary than the code costs to write ⇒ ⇒ ⇒ ⇒ ⇒
//! **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The rows are the same rows** ⇒ ⇒ — the decoder builds the same
//! structs the JSON path builds ⇒ ⇒ (see [`crate::otel`]) ⇒ ⇒ ⇒ — so the
//! two encodings cannot drift apart ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use anyhow::{anyhow, Result};

use crate::otel::{
    AnyValue, ArrayValue, ExportLogsRequest, ExportMetricsRequest, ExportTracesRequest, KeyValue,
    KeyValueList, Resource, Scope,
};

// --------------------------------------------------------------------------------------
// The wire
// --------------------------------------------------------------------------------------

/// **A cursor over the bytes of one message.**
///
/// ⇒ ⇒ **The wire format has five kinds of field** ⇒ ⇒ — a varint, a
/// thirty-two bit number, a sixty-four bit number, a length, and a group
/// (which proto3 does not use) ⇒ ⇒ ⇒.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, at: 0 }
    }

    /// **Is there anything left?** ⇒ ⇒ — a message ends when its bytes do ⇒ ⇒ ⇒.
    fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    /// **A varint** — the little-endian base 128 number ⇒ ⇒.
    fn varint(&mut self) -> Result<u64> {
        let mut out: u64 = 0;
        let mut shift = 0;
        loop {
            let Some(byte) = self.bytes.get(self.at).copied() else {
                return Err(anyhow!("the varint runs past the end of the message"));
            };
            self.at += 1;
            // **Seven bits at a time** ⇒ ⇒ — and the eighth says there is more
            // ⇒ ⇒ ⇒.
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift >= 64 {
                return Err(anyhow!("the varint is longer than sixty-four bits"));
            }
        }
    }

    /// **A thirty-two bit number** — four bytes, little-endian ⇒ ⇒.
    fn fixed32(&mut self) -> Result<u32> {
        let body = self.take(4)?;
        Ok(u32::from_le_bytes([body[0], body[1], body[2], body[3]]))
    }

    /// **A sixty-four bit number** — eight bytes, little-endian ⇒ ⇒.
    fn fixed64(&mut self) -> Result<u64> {
        let body = self.take(8)?;
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(body);
        Ok(u64::from_le_bytes(bytes))
    }

    /// **A length and what it says** ⇒ ⇒ — the bytes of a string, of a
    /// message, of a repeated field packed together ⇒ ⇒ ⇒.
    fn length_delimited(&mut self) -> Result<&'a [u8]> {
        let length = self.varint()? as usize;
        self.take(length)
    }

    /// **Some bytes** ⇒ ⇒ — and the cursor moves past them ⇒ ⇒ ⇒.
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self.at + length;
        if end > self.bytes.len() {
            return Err(anyhow!("the field runs past the end of the message"));
        }
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    /// **A string** ⇒ ⇒ — the bytes are UTF-8 ⇒ ⇒ ⇒.
    fn string(&mut self) -> Result<String> {
        let body = self.length_delimited()?;
        String::from_utf8(body.to_vec()).map_err(|error| anyhow!("the string is not UTF-8: {error}"))
    }

    /// **The next field's number and its kind** ⇒ ⇒.
    fn field(&mut self) -> Result<(u32, u8)> {
        let key = self.varint()?;
        let number = (key >> 3) as u32;
        let wire = (key & 0x7) as u8;
        if number == 0 {
            return Err(anyhow!("the field number is zero"));
        }
        Ok((number, wire))
    }

    /// **Skip a field we do not want** ⇒ ⇒ — and the standard says a reader
    /// must be able to skip what it does not know ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒
    /// ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn skip(&mut self, wire: u8) -> Result<()> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => {
                self.take(8)?;
            }
            2 => {
                self.length_delimited()?;
            }
            5 => {
                self.take(4)?;
            }
            other => return Err(anyhow!("the wire kind {other} is not a kind")),
        }
        Ok(())
    }
}

/// **A signed number in the zig-zag form** ⇒ ⇒ — the standard's own way of
/// saying a small signed number in few bytes ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn zigzag(value: u64) -> i32 {
    let value = value as u32;
    ((value >> 1) as i32) ^ -((value & 1) as i32)
}

/// **The bytes of a message** ⇒ ⇒ — and the reader over them ⇒ ⇒ ⇒.
fn reader(bytes: &[u8]) -> Reader<'_> {
    Reader::new(bytes)
}

/// **A field's body, when it is the kind we expected** ⇒ ⇒ — and the field
/// is skipped when it is not ⇒ ⇒ ⇒.
fn body<'a>(reader: &mut Reader<'a>, wire: u8) -> Result<Option<&'a [u8]>> {
    if wire == 2 {
        Ok(Some(reader.length_delimited()?))
    } else {
        reader.skip(wire)?;
        Ok(None)
    }
}

// --------------------------------------------------------------------------------------
// The shared parts
// --------------------------------------------------------------------------------------

/// **One attribute** ⇒ ⇒ — a name and a value ⇒ ⇒ ⇒.
fn key_value(bytes: &[u8]) -> Result<KeyValue> {
    let mut out = KeyValue::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.key = reader.string()?,
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.value = Some(any_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One value** ⇒ ⇒ — the kinds OTel has ⇒ ⇒ ⇒.
fn any_value(bytes: &[u8]) -> Result<AnyValue> {
    let mut out = AnyValue::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.string_value = Some(reader.string()?),
            2 if wire == 0 => out.bool_value = Some(reader.varint()? != 0),
            3 if wire == 0 => out.int_value = Some(reader.varint()? as i64),
            4 if wire == 1 => out.double_value = Some(f64::from_bits(reader.fixed64()?)),
            5 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.array_value = Some(array_value(body)?);
                }
            }
            6 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.kvlist_value = Some(key_value_list(body)?);
                }
            }
            7 if wire == 2 => out.bytes_value = Some(base64(reader.length_delimited()?)),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The values of an array** ⇒ ⇒.
fn array_value(bytes: &[u8]) -> Result<ArrayValue> {
    let mut out = ArrayValue::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.values.push(any_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The values of a map** ⇒ ⇒.
fn key_value_list(bytes: &[u8]) -> Result<KeyValueList> {
    let mut out = KeyValueList::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.values.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The resource** ⇒ ⇒ — the thing the telemetry is about ⇒ ⇒ ⇒.
fn resource(bytes: &[u8]) -> Result<Resource> {
    let mut out = Resource::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            // **The count of the attributes the exporter dropped** ⇒ ⇒ — the
            // resource's second field ⇒ ⇒ ⇒ — and it is the only sign that
            // the resource is not whole ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
            // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            2 if wire == 0 => out.dropped_attributes_count = Some(reader.varint()? as u32),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The scope** ⇒ ⇒ — the instrumentation that made the record ⇒ ⇒ ⇒.
fn scope(bytes: &[u8]) -> Result<Scope> {
    let mut out = Scope::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.name = Some(reader.string()?),
            2 if wire == 2 => out.version = Some(reader.string()?),
            3 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

// --------------------------------------------------------------------------------------
// The logs
// --------------------------------------------------------------------------------------

/// **The rows of one OTLP logs request, protobuf and all** ⇒ ⇒ — the
/// resources and the records ⇒ ⇒ ⇒.
pub fn logs_of_protobuf(bytes: &[u8]) -> Result<(Vec<crate::otel::OtelResource>, Vec<crate::otel::OtelLog>)> {
    let request = export_logs_request(bytes)?;
    crate::otel::logs_of(&request)
}

/// **The request itself** ⇒ ⇒ — the same struct the JSON path fills ⇒ ⇒ ⇒.
fn export_logs_request(bytes: &[u8]) -> Result<ExportLogsRequest> {
    let mut out = ExportLogsRequest::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource_logs.push(resource_logs(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The logs of one resource** ⇒ ⇒.
fn resource_logs(bytes: &[u8]) -> Result<crate::otel::ResourceLogs> {
    let mut out = crate::otel::ResourceLogs::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource = Some(resource(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope_logs.push(scope_logs(body)?);
                }
            }
            // **The schema url** ⇒ ⇒ — the standard's place for it ⇒ ⇒ ⇒.
            3 if wire == 2 => out.schema_url = Some(reader.string()?),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The logs of one scope** ⇒ ⇒.
fn scope_logs(bytes: &[u8]) -> Result<crate::otel::ScopeLogs> {
    let mut out = crate::otel::ScopeLogs::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope = Some(scope(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.log_records.push(log_record(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One log record** ⇒ ⇒.
fn log_record(bytes: &[u8]) -> Result<crate::otel::LogRecord> {
    let mut out = crate::otel::LogRecord::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            11 if wire == 1 => out.observed_time_unix_nano = Some(reader.fixed64()?.to_string()),
            2 if wire == 0 => out.severity_number = Some(reader.varint()? as i32),
            3 if wire == 2 => out.severity_text = Some(reader.string()?),
            5 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.body = Some(any_value(body)?);
                }
            }
            6 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            7 if wire == 0 => out.dropped_attributes_count = Some(reader.varint()? as u32),
            8 if wire == 5 => out.flags = Some(reader.fixed32()?),
            9 if wire == 2 => out.trace_id = Some(hex(reader.length_delimited()?)),
            10 if wire == 2 => out.span_id = Some(hex(reader.length_delimited()?)),
            // **The event's name** ⇒ ⇒ — what the record is about ⇒ ⇒ ⇒.
            12 if wire == 2 => out.event_name = Some(reader.string()?),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

// --------------------------------------------------------------------------------------
// The metrics
// --------------------------------------------------------------------------------------

/// **The rows of one OTLP metrics request** ⇒ ⇒ — the resources and the
/// points ⇒ ⇒ ⇒.
pub fn metrics_of_protobuf(bytes: &[u8]) -> Result<(Vec<crate::otel::OtelResource>, Vec<crate::otel::OtelMetric>)> {
    let request = export_metrics_request(bytes)?;
    crate::otel::metrics_of(&request)
}

/// **The request itself** ⇒ ⇒.
fn export_metrics_request(bytes: &[u8]) -> Result<ExportMetricsRequest> {
    let mut out = ExportMetricsRequest::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource_metrics.push(resource_metrics(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The metrics of one resource** ⇒ ⇒.
fn resource_metrics(bytes: &[u8]) -> Result<crate::otel::ResourceMetrics> {
    let mut out = crate::otel::ResourceMetrics::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource = Some(resource(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope_metrics.push(scope_metrics(body)?);
                }
            }
            // **The schema url** ⇒ ⇒ — the standard's place for it ⇒ ⇒ ⇒.
            3 if wire == 2 => out.schema_url = Some(reader.string()?),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The metrics of one scope** ⇒ ⇒.
fn scope_metrics(bytes: &[u8]) -> Result<crate::otel::ScopeMetrics> {
    let mut out = crate::otel::ScopeMetrics::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope = Some(scope(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.metrics.push(metric(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One metric** ⇒ ⇒ — the name, and the points of one kind ⇒ ⇒ ⇒.
fn metric(bytes: &[u8]) -> Result<crate::otel::Metric> {
    let mut out = crate::otel::Metric::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.name = reader.string()?,
            2 if wire == 2 => out.description = Some(reader.string()?),
            3 if wire == 2 => out.unit = Some(reader.string()?),
            5 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.gauge = Some(gauge(body)?);
                }
            }
            7 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.sum = Some(sum(body)?);
                }
            }
            9 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.histogram = Some(histogram(body)?);
                }
            }
            10 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.exponential_histogram = Some(exponential_histogram(body)?);
                }
            }
            11 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.summary = Some(summary(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **A gauge** ⇒ ⇒ — its points ⇒ ⇒ ⇒.
fn gauge(bytes: &[u8]) -> Result<crate::otel::Gauge> {
    let mut out = crate::otel::Gauge::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.data_points.push(number_point(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **A sum** ⇒ ⇒ — its points, and whether it only goes up ⇒ ⇒ ⇒.
fn sum(bytes: &[u8]) -> Result<crate::otel::Sum> {
    let mut out = crate::otel::Sum::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.data_points.push(number_point(body)?);
                }
            }
            2 if wire == 0 => out.aggregation_temporality = Some(reader.varint()? as i32),
            3 if wire == 0 => out.is_monotonic = Some(reader.varint()? != 0),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One number** ⇒ ⇒ — a gauge's or a sum's point ⇒ ⇒ ⇒.
fn number_point(bytes: &[u8]) -> Result<crate::otel::NumberPoint> {
    let mut out = crate::otel::NumberPoint::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 1 => out.start_time_unix_nano = Some(reader.fixed64()?.to_string()),
            3 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            4 if wire == 1 => out.as_double = Some(f64::from_bits(reader.fixed64()?)),
            6 if wire == 1 => out.as_int = Some(reader.fixed64()? as i64),
            7 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            // **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
            5 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.exemplars.push(exemplar(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **A histogram** ⇒ ⇒ — its points, and the buckets they hold ⇒ ⇒ ⇒.
fn histogram(bytes: &[u8]) -> Result<crate::otel::Histogram> {
    let mut out = crate::otel::Histogram::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.data_points.push(histogram_point(body)?);
                }
            }
            // **The temporality** ⇒ ⇒ — the standard's own numbers ⇒ ⇒ ⇒.
            2 if wire == 0 => out.aggregation_temporality = Some(reader.varint()? as i32),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One histogram point** ⇒ ⇒ — the buckets, and their bounds ⇒ ⇒ ⇒.
fn histogram_point(bytes: &[u8]) -> Result<crate::otel::HistogramPoint> {
    let mut out = crate::otel::HistogramPoint::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 1 => out.start_time_unix_nano = Some(reader.fixed64()?.to_string()),
            3 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            4 if wire == 1 => out.count = Some(reader.fixed64()?),
            5 if wire == 1 => out.sum = Some(f64::from_bits(reader.fixed64()?)),
            // **The counts are sixty-four bit numbers** ⇒ ⇒ — the standard
            // packs them as such ⇒ ⇒ (not as varints) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
            // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            6 if wire == 2 => out.bucket_counts.extend(packed_fixed64(reader.length_delimited()?)?),
            7 if wire == 2 => out.explicit_bounds.extend(packed_doubles(reader.length_delimited()?)?),
            // **The smallest and the largest** ⇒ ⇒ — and they have their own
            // presence in the standard ⇒ ⇒ (so a zero is on the wire) ⇒ ⇒ ⇒.
            11 if wire == 1 => out.min = Some(f64::from_bits(reader.fixed64()?)),
            12 if wire == 1 => out.max = Some(f64::from_bits(reader.fixed64()?)),
            // **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
            8 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.exemplars.push(exemplar(body)?);
                }
            }
            9 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    // **The count is always there** ⇒ ⇒ — and proto3 leaves a zero out ⇒ ⇒
    // (so a zero and an absent field are the same on this wire) ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if out.count.is_none() {
        out.count = Some(0);
    }
    Ok(out)
}

/// **An exponential histogram** ⇒ ⇒ — its points, and their scale ⇒ ⇒ ⇒.
fn exponential_histogram(bytes: &[u8]) -> Result<crate::otel::ExponentialHistogram> {
    let mut out = crate::otel::ExponentialHistogram::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.data_points.push(exponential_histogram_point(body)?);
                }
            }
            // **The temporality** ⇒ ⇒ — the standard's own numbers ⇒ ⇒ ⇒.
            2 if wire == 0 => out.aggregation_temporality = Some(reader.varint()? as i32),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One exponential histogram point** ⇒ ⇒ — the buckets, and their scale ⇒
/// ⇒ ⇒.
fn exponential_histogram_point(bytes: &[u8]) -> Result<crate::otel::ExponentialHistogramPoint> {
    let mut out = crate::otel::ExponentialHistogramPoint::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 1 => out.start_time_unix_nano = Some(reader.fixed64()?.to_string()),
            3 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            4 if wire == 1 => out.count = Some(reader.fixed64()?),
            5 if wire == 1 => out.sum = Some(f64::from_bits(reader.fixed64()?)),
            // **The scale is a signed number in the zig-zag form** ⇒ ⇒ —
            // the standard's own way of saying a small number in few bytes
            // ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            6 if wire == 0 => out.scale = Some(zigzag(reader.varint()?)),
            7 if wire == 1 => out.zero_count = Some(reader.fixed64()?),
            // **The smallest and the largest** ⇒ ⇒ — they have their own
            // presence in the standard ⇒ ⇒ ⇒.
            12 if wire == 1 => out.min = Some(f64::from_bits(reader.fixed64()?)),
            13 if wire == 1 => out.max = Some(f64::from_bits(reader.fixed64()?)),
            // **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒.
            11 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.exemplars.push(exemplar(body)?);
                }
            }
            // **The buckets** ⇒ ⇒ — the positive ones and the negative ones
            // ⇒ ⇒ — and they are the same shape as the JSON's ⇒ ⇒ ⇒.
            8 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.positive = Some(buckets(body)?);
                }
            }
            9 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.negative = Some(buckets(body)?);
                }
            }
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    // **The three numbers proto3 leaves out when they are zero** ⇒ ⇒ — the
    // count, the scale and the zeroes ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if out.count.is_none() {
        out.count = Some(0);
    }
    if out.scale.is_none() {
        out.scale = Some(0);
    }
    if out.zero_count.is_none() {
        out.zero_count = Some(0);
    }
    Ok(out)
}

/// **The buckets of an exponential histogram** ⇒ ⇒ — the offset and the
/// counts ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The offset is a signed number in the zig-zag form** ⇒ ⇒ — the
/// standard's own way of saying a small negative number in few bytes ⇒ ⇒ ⇒
/// ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn buckets(bytes: &[u8]) -> Result<crate::otel::Buckets> {
    let mut out = crate::otel::Buckets::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 0 => out.offset = Some(zigzag(reader.varint()?)),
            2 if wire == 2 => {
                out.bucket_counts.extend(packed_varints(reader.length_delimited()?)?)
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One exemplar** ⇒ ⇒ — the trace a metric point stands for ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The ids are hex** ⇒ ⇒ — the same spelling our columns use ⇒ ⇒ ⇒ —
/// and the value keeps its number ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn exemplar(bytes: &[u8]) -> Result<crate::otel::Exemplar> {
    let mut out = crate::otel::Exemplar::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            3 if wire == 1 => out.as_double = Some(f64::from_bits(reader.fixed64()?)),
            4 if wire == 2 => out.span_id = Some(hex(reader.length_delimited()?)),
            5 if wire == 2 => out.trace_id = Some(hex(reader.length_delimited()?)),
            6 if wire == 1 => out.as_int = Some(reader.fixed64()? as i64),
            7 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.filtered_attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **A summary** ⇒ ⇒ — its points, and their quantiles ⇒ ⇒ ⇒.
fn summary(bytes: &[u8]) -> Result<crate::otel::Summary> {
    let mut out = crate::otel::Summary::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.data_points.push(summary_point(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One summary point** ⇒ ⇒ — the quantiles ⇒ ⇒ ⇒.
fn summary_point(bytes: &[u8]) -> Result<crate::otel::SummaryPoint> {
    let mut out = crate::otel::SummaryPoint::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 1 => out.start_time_unix_nano = Some(reader.fixed64()?.to_string()),
            3 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            4 if wire == 1 => out.count = Some(reader.fixed64()?),
            5 if wire == 1 => out.sum = Some(f64::from_bits(reader.fixed64()?)),
            6 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.quantile_values.push(quantile_value(body)?);
                }
            }
            7 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    // **The count and the sum** ⇒ ⇒ — proto3 leaves a zero out ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if out.count.is_none() {
        out.count = Some(0);
    }
    if out.sum.is_none() {
        out.sum = Some(0.0);
    }
    Ok(out)
}

/// **One quantile** ⇒ ⇒ — where it is and what it is ⇒ ⇒ ⇒.
fn quantile_value(bytes: &[u8]) -> Result<crate::otel::QuantileValue> {
    let mut out = crate::otel::QuantileValue::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 1 => out.quantile = Some(f64::from_bits(reader.fixed64()?)),
            2 if wire == 1 => out.value = Some(f64::from_bits(reader.fixed64()?)),
            _ => reader.skip(wire)?,
        }
    }
    // **The two numbers proto3 leaves out when they are zero** ⇒ ⇒ — and a
    // quantile's value of zero is a value ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if out.quantile.is_none() {
        out.quantile = Some(0.0);
    }
    if out.value.is_none() {
        out.value = Some(0.0);
    }
    Ok(out)
}

// --------------------------------------------------------------------------------------
// The traces
// --------------------------------------------------------------------------------------

/// **The rows of one OTLP traces request** ⇒ ⇒ — the resources and the spans
/// ⇒ ⇒ ⇒.
pub fn spans_of_protobuf(bytes: &[u8]) -> Result<(Vec<crate::otel::OtelResource>, Vec<crate::otel::OtelSpan>)> {
    let request = export_traces_request(bytes)?;
    crate::otel::spans_of(&request)
}

/// **The request itself** ⇒ ⇒.
fn export_traces_request(bytes: &[u8]) -> Result<ExportTracesRequest> {
    let mut out = ExportTracesRequest::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource_spans.push(resource_spans(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The spans of one resource** ⇒ ⇒.
fn resource_spans(bytes: &[u8]) -> Result<crate::otel::ResourceSpans> {
    let mut out = crate::otel::ResourceSpans::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.resource = Some(resource(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope_spans.push(scope_spans(body)?);
                }
            }
            // **The schema url** ⇒ ⇒ — the standard's place for it ⇒ ⇒ ⇒.
            3 if wire == 2 => out.schema_url = Some(reader.string()?),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The spans of one scope** ⇒ ⇒.
fn scope_spans(bytes: &[u8]) -> Result<crate::otel::ScopeSpans> {
    let mut out = crate::otel::ScopeSpans::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.scope = Some(scope(body)?);
                }
            }
            2 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.spans.push(span(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One span** ⇒ ⇒.
fn span(bytes: &[u8]) -> Result<crate::otel::Span> {
    let mut out = crate::otel::Span::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.trace_id = Some(hex(reader.length_delimited()?)),
            2 if wire == 2 => out.span_id = Some(hex(reader.length_delimited()?)),
            3 if wire == 2 => out.trace_state = Some(reader.string()?),
            4 if wire == 2 => out.parent_span_id = Some(hex(reader.length_delimited()?)),
            5 if wire == 2 => out.name = Some(reader.string()?),
            6 if wire == 0 => out.kind = Some(reader.varint()? as i32),
            7 if wire == 1 => out.start_time_unix_nano = Some(reader.fixed64()?.to_string()),
            8 if wire == 1 => out.end_time_unix_nano = Some(reader.fixed64()?.to_string()),
            9 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            11 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.events.push(span_event(body)?);
                }
            }
            13 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.links.push(span_link(body)?);
                }
            }
            15 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.status = Some(status(body)?);
                }
            }
            16 if wire == 5 => out.flags = Some(reader.fixed32()?),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One event of a span** ⇒ ⇒.
fn span_event(bytes: &[u8]) -> Result<crate::otel::SpanEvent> {
    let mut out = crate::otel::SpanEvent::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 1 => out.time_unix_nano = Some(reader.fixed64()?.to_string()),
            2 if wire == 2 => out.name = Some(reader.string()?),
            3 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **One link of a span** ⇒ ⇒.
fn span_link(bytes: &[u8]) -> Result<crate::otel::SpanLink> {
    let mut out = crate::otel::SpanLink::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            1 if wire == 2 => out.trace_id = Some(hex(reader.length_delimited()?)),
            2 if wire == 2 => out.span_id = Some(hex(reader.length_delimited()?)),
            3 if wire == 2 => out.trace_state = Some(reader.string()?),
            4 => {
                if let Some(body) = body(&mut reader, wire)? {
                    out.attributes.push(key_value(body)?);
                }
            }
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

/// **The status of a span** ⇒ ⇒.
fn status(bytes: &[u8]) -> Result<crate::otel::Status> {
    let mut out = crate::otel::Status::default();
    let mut reader = reader(bytes);
    while !reader.done() {
        let (number, wire) = reader.field()?;
        match number {
            2 if wire == 2 => out.message = Some(reader.string()?),
            3 if wire == 0 => out.code = Some(reader.varint()? as i32),
            _ => reader.skip(wire)?,
        }
    }
    Ok(out)
}

// --------------------------------------------------------------------------------------
// The little helpers
// --------------------------------------------------------------------------------------

/// **The bytes as hex** ⇒ ⇒ — the ids are hex in our columns ⇒ ⇒ ⇒.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// **The bytes as base64** ⇒ ⇒ — the JSON encoding's own form of a byte
/// string ⇒ ⇒ ⇒.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let three = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((three >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((three >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((three >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(three & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// **A packed run of varints** ⇒ ⇒ — the repeated numbers of a protobuf field
/// come as one block ⇒ ⇒ ⇒.
fn packed_varints(bytes: &[u8]) -> Result<Vec<u64>> {
    let mut out = Vec::new();
    let mut reader = reader(bytes);
    while !reader.done() {
        out.push(reader.varint()?);
    }
    Ok(out)
}

/// **A packed run of sixty-four bit numbers** ⇒ ⇒ — the counts of a
/// histogram's buckets come as one block ⇒ ⇒ ⇒.
fn packed_fixed64(bytes: &[u8]) -> Result<Vec<u64>> {
    let mut out = Vec::new();
    let mut reader = reader(bytes);
    while !reader.done() {
        out.push(reader.fixed64()?);
    }
    Ok(out)
}

/// **A packed run of sixty-four bit numbers** ⇒ ⇒ — the bounds of a
/// histogram come as one block ⇒ ⇒ ⇒.
fn packed_doubles(bytes: &[u8]) -> Result<Vec<f64>> {
    let mut out = Vec::new();
    let mut reader = reader(bytes);
    while !reader.done() {
        out.push(f64::from_bits(reader.fixed64()?));
    }
    Ok(out)
}
