use crate::model::{Component, Confidence, SensorReading};
use crate::sampler::Snapshot;
use crate::energy::{self, EnergyStats};
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Debug)]
pub enum StorageError {
    OpenFailed(String),
    QueryFailed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregatedReading {
    pub component: Component,
    pub confidence: Confidence,
    pub timestamp: DateTime<Utc>,
    pub avg_watts: f64,
    pub min_watts: f64,
    pub max_watts: f64,
    pub samples: u64,
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    pub fn open(path: &std::path::Path) -> Result<Self, StorageError> {
        let conn = Connection::open(path).map_err(|e| StorageError::OpenFailed(e.to_string()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| StorageError::OpenFailed(e.to_string()))?;
        conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get::<_, String>(0))
            .map_err(|e| StorageError::OpenFailed(e.to_string()))?;
        // Keep SQLite's default synchronous level for durable energy/tariff data.
        let mut storage = Self { conn };
        storage.create_schema()?;
        // Upgrade existing installations: recover energy from actual raw total readings.
        // Aggregated history is intentionally not counted as uninterrupted observation.
        if !energy::has_samples(&storage.conn, "local")
            .map_err(|e| StorageError::QueryFailed(e.to_string()))? {
            let history = {
                let mut stmt = storage.conn.prepare(
                    r#"SELECT CAST(strftime('%s',ts) AS INTEGER),watts,confidence
                     FROM readings WHERE component='"Total"' ORDER BY ts ASC"#
                ).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
                let rows = stmt.query_map([], |r| Ok((
                    r.get::<_,i64>(0)?,r.get::<_,f64>(1)?,r.get::<_,String>(2)? == "estimated"
                ))).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| StorageError::QueryFailed(e.to_string()))?
            };
            energy::import_samples(&mut storage.conn, "local", &history, 600)
                .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        }
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn =
            Connection::open_in_memory().map_err(|e| StorageError::OpenFailed(e.to_string()))?;
        let storage = Self { conn };
        storage.create_schema()?;
        Ok(storage)
    }

    fn create_schema(&self) -> Result<(), StorageError> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS readings (
                    component   TEXT NOT NULL,
                    watts       REAL NOT NULL,
                    confidence  TEXT NOT NULL,
                    ts          TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_readings_ts ON readings(ts);
                CREATE INDEX IF NOT EXISTS idx_readings_component_ts ON readings(component, ts);
                CREATE TABLE IF NOT EXISTS history_rollups (
                    component TEXT NOT NULL,
                    confidence TEXT NOT NULL,
                    bucket_seconds INTEGER NOT NULL,
                    bucket_epoch INTEGER NOT NULL,
                    avg_watts REAL NOT NULL,
                    min_watts REAL NOT NULL,
                    max_watts REAL NOT NULL,
                    samples INTEGER NOT NULL,
                    PRIMARY KEY (component, confidence, bucket_seconds, bucket_epoch)
                );
                CREATE INDEX IF NOT EXISTS idx_history_rollups_epoch ON history_rollups(bucket_epoch);",
            )
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        energy::init(&self.conn).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        Ok(())
    }

    pub fn record_energy(&mut self, total: &SensorReading, max_gap: i64) -> Result<(), StorageError> {
        energy::record(&mut self.conn,"local",total.timestamp.timestamp(),total.watts,
            total.confidence == Confidence::Estimated,max_gap)
            .map_err(|e| StorageError::QueryFailed(e.to_string()))
    }

    /// Connection accessor for the opt-in French tariff SQLite module.
    pub fn tariff_connection(&self) -> &Connection { &self.conn }

    pub fn energy_stats(&self, from: Option<i64>, to: i64) -> Result<EnergyStats,StorageError> {
        energy::stats(&self.conn,"local",from,to)
            .map_err(|e| StorageError::QueryFailed(e.to_string()))
    }

    pub fn insert_reading(&self, reading: &SensorReading) -> Result<(), StorageError> {
        let component_json = serde_json::to_string(&reading.component)
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        let confidence = match reading.confidence {
            Confidence::Measured => "measured",
            Confidence::Estimated => "estimated",
        };

        self.conn
            .prepare_cached("INSERT INTO readings (component, watts, confidence, ts) VALUES (?1, ?2, ?3, ?4)")
            .and_then(|mut statement| statement.execute(rusqlite::params![
                    component_json,
                    reading.watts,
                    confidence,
                    reading.timestamp.to_rfc3339()
                ]))
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;

        Ok(())
    }

    /// Store one sampling cycle atomically, without changing history retention.
    pub fn insert_snapshot(&self, snapshot: &Snapshot) -> Result<usize, StorageError> {
        let tx = self.conn.unchecked_transaction()
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        let mut inserted = 0;
        for reading in snapshot.readings() {
            self.insert_reading(reading)?;
            inserted += 1;
        }
        if let Some(total) = snapshot.total() {
            self.insert_reading(&total)?;
            inserted += 1;
        }
        tx.commit().map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        Ok(inserted)
    }

    pub fn readings_since(&self, since: DateTime<Utc>) -> Result<Vec<SensorReading>, StorageError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT component, watts, confidence, ts
                 FROM readings
                 WHERE ts >= ?1
                 ORDER BY ts ASC",
            )
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;

        let rows = stmt
            .query_map([since.to_rfc3339()], |row| {
                let component_json: String = row.get(0)?;
                let watts: f64 = row.get(1)?;
                let confidence_text: String = row.get(2)?;
                let ts_text: String = row.get(3)?;
                Ok((component_json, watts, confidence_text, ts_text))
            })
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;

        let mut readings = Vec::new();
        for row in rows {
            let (component_json, watts, confidence_text, ts_text) =
                row.map_err(|e| StorageError::QueryFailed(e.to_string()))?;

            let component: Component = serde_json::from_str(&component_json)
                .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
            let confidence = if confidence_text == "measured" {
                Confidence::Measured
            } else {
                Confidence::Estimated
            };
            let timestamp = DateTime::parse_from_rfc3339(&ts_text)
                .map_err(|e| StorageError::QueryFailed(e.to_string()))?
                .with_timezone(&Utc);

            readings.push(SensorReading {
                component,
                watts,
                confidence,
                timestamp,
            });
        }

        Ok(readings)
    }

    pub fn aggregated_since(
        &self,
        since: DateTime<Utc>,
        bucket_seconds: u64,
    ) -> Result<Vec<AggregatedReading>, StorageError> {
        let bucket_seconds = bucket_seconds.max(1) as i64;
        let since_epoch = since.timestamp();
        let mut stmt = self.conn.prepare(
            "WITH source AS (
                SELECT component, confidence, CAST(strftime('%s', ts) AS INTEGER) AS sample_epoch,
                       watts AS avg_watts, watts AS min_watts, watts AS max_watts, 1 AS samples
                FROM readings WHERE ts >= ?2
                UNION ALL
                SELECT component, confidence, bucket_epoch, avg_watts, min_watts, max_watts, samples
                FROM history_rollups WHERE bucket_epoch >= ?3
             )
             SELECT component, confidence, (sample_epoch / ?1) * ?1,
                    SUM(avg_watts * samples) / SUM(samples), MIN(min_watts), MAX(max_watts), SUM(samples)
             FROM source
             GROUP BY component, confidence, (sample_epoch / ?1) * ?1
             ORDER BY (sample_epoch / ?1) * ?1 ASC, component ASC"
        ).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        let rows = stmt.query_map(rusqlite::params![bucket_seconds, since.to_rfc3339(), since_epoch], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, f64>(3)?, row.get::<_, f64>(4)?, row.get::<_, f64>(5)?, row.get::<_, i64>(6)?))
        }).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        let mut readings = Vec::new();
        for row in rows {
            let (component_json, confidence_text, bucket_epoch, avg_watts, min_watts, max_watts, samples) = row.map_err(|e| StorageError::QueryFailed(e.to_string()))?;
            let component: Component = serde_json::from_str(&component_json).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
            let confidence = if confidence_text == "measured" { Confidence::Measured } else { Confidence::Estimated };
            let timestamp = DateTime::<Utc>::from_timestamp(bucket_epoch, 0).ok_or_else(|| StorageError::QueryFailed(format!("invalid bucket timestamp {bucket_epoch}")))?;
            readings.push(AggregatedReading { component, confidence, timestamp, avg_watts, min_watts, max_watts, samples: samples.max(0) as u64 });
        }
        Ok(readings)
    }

    pub fn compact_history(&mut self, now: DateTime<Utc>) -> Result<(), StorageError> {
        const Q15: i64 = 900;
        const H1: i64 = 3600;
        let raw_cutoff = (now - chrono::Duration::days(30)).to_rfc3339();
        let hourly_cutoff = (now - chrono::Duration::days(365)).timestamp();
        let tx = self.conn.transaction().map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        tx.execute("INSERT OR REPLACE INTO history_rollups (component, confidence, bucket_seconds, bucket_epoch, avg_watts, min_watts, max_watts, samples)
                    SELECT component, confidence, ?1, (CAST(strftime('%s', ts) AS INTEGER) / ?1) * ?1, AVG(watts), MIN(watts), MAX(watts), COUNT(*)
                    FROM readings WHERE ts < ?2 GROUP BY component, confidence, (CAST(strftime('%s', ts) AS INTEGER) / ?1) * ?1",
                   rusqlite::params![Q15, raw_cutoff]).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        tx.execute("DELETE FROM readings WHERE ts < ?1", [&raw_cutoff]).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        tx.execute("INSERT OR REPLACE INTO history_rollups (component, confidence, bucket_seconds, bucket_epoch, avg_watts, min_watts, max_watts, samples)
                    SELECT component, confidence, ?1, (bucket_epoch / ?1) * ?1, SUM(avg_watts * samples) / SUM(samples), MIN(min_watts), MAX(max_watts), SUM(samples)
                    FROM history_rollups WHERE bucket_seconds = ?2 AND bucket_epoch < ?3 GROUP BY component, confidence, (bucket_epoch / ?1) * ?1",
                   rusqlite::params![H1, Q15, hourly_cutoff]).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        tx.execute("DELETE FROM history_rollups WHERE bucket_seconds = ?1 AND bucket_epoch < ?2", rusqlite::params![Q15, hourly_cutoff]).map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        tx.commit().map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        energy::compact(&mut self.conn, now.timestamp())
            .map_err(|e| StorageError::QueryFailed(e.to_string()))?;
        Ok(())
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn reading(
        component: Component,
        watts: f64,
        confidence: Confidence,
        timestamp: DateTime<Utc>,
    ) -> SensorReading {
        SensorReading {
            component,
            watts,
            confidence,
            timestamp,
        }
    }

    #[test]
    fn a_stored_reading_can_be_read_back() {
        let storage = Storage::open_in_memory().unwrap();
        let now = Utc::now();
        storage
            .insert_reading(&reading(Component::Cpu, 12.5, Confidence::Measured, now))
            .unwrap();

        let readings = storage.readings_since(now - Duration::seconds(1)).unwrap();

        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].component, Component::Cpu);
        assert_eq!(readings[0].watts, 12.5);
        assert_eq!(readings[0].confidence, Confidence::Measured);
    }

    #[test]
    fn a_reading_with_data_carrying_component_round_trips_correctly() {
        let storage = Storage::open_in_memory().unwrap();
        let now = Utc::now();
        storage
            .insert_reading(&reading(
                Component::Disk("sda".to_string()),
                3.0,
                Confidence::Estimated,
                now,
            ))
            .unwrap();

        let readings = storage.readings_since(now - Duration::seconds(1)).unwrap();

        assert_eq!(readings[0].component, Component::Disk("sda".to_string()));
    }

    #[test]
    fn readings_before_the_cutoff_are_excluded() {
        let storage = Storage::open_in_memory().unwrap();
        let old = Utc::now() - Duration::hours(2);
        let recent = Utc::now();

        storage
            .insert_reading(&reading(Component::Cpu, 5.0, Confidence::Measured, old))
            .unwrap();
        storage
            .insert_reading(&reading(Component::Cpu, 8.0, Confidence::Measured, recent))
            .unwrap();

        let readings = storage
            .readings_since(recent - Duration::minutes(1))
            .unwrap();

        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].watts, 8.0);
    }

    #[test]
    fn readings_come_back_oldest_first() {
        let storage = Storage::open_in_memory().unwrap();
        let t0 = Utc::now() - Duration::seconds(10);
        let t1 = Utc::now();

        storage
            .insert_reading(&reading(Component::Cpu, 8.0, Confidence::Measured, t1))
            .unwrap();
        storage
            .insert_reading(&reading(Component::Cpu, 5.0, Confidence::Measured, t0))
            .unwrap();

        let readings = storage.readings_since(t0 - Duration::seconds(1)).unwrap();

        assert_eq!(readings[0].watts, 5.0);
        assert_eq!(readings[1].watts, 8.0);
    }

    #[test]
    fn migrates_legacy_total_samples_with_json_component_label() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-powerwatch.sqlite");
        let start = DateTime::<Utc>::from_timestamp(1_700_000_100, 0).unwrap();
        {
            let old = Storage::open(&path).unwrap();
            old.insert_reading(&reading(Component::Total, 30.0, Confidence::Estimated, start)).unwrap();
            old.insert_reading(&reading(Component::Total, 30.0, Confidence::Estimated,
                start + Duration::seconds(60))).unwrap();
        }
        let upgraded = Storage::open(&path).unwrap();
        let stats = upgraded.energy_stats(None, start.timestamp() + 120).unwrap();
        assert!((stats.energy_kwh - 30.0 * 60.0 / 3_600_000.0).abs() < 1e-10);
        assert_eq!(stats.coverage_seconds, 60.0);
        drop(upgraded);
        let reopened = Storage::open(&path).unwrap();
        assert!((reopened.energy_stats(None, start.timestamp() + 120).unwrap().energy_kwh
            - stats.energy_kwh).abs() < 1e-10);
    }

    #[test]
    fn energy_ledger_survives_history_compaction() {
        let mut storage=Storage::open_in_memory().unwrap();
        let start=DateTime::<Utc>::from_timestamp(1700000100,0).unwrap();
        storage.record_energy(&reading(Component::Total,30.0,Confidence::Estimated,start),180).unwrap();
        storage.record_energy(&reading(Component::Total,30.0,Confidence::Estimated,start+Duration::seconds(60)),180).unwrap();
        let end=(start.timestamp().div_euclid(3600)+1)*3600;
        let before=storage.energy_stats(None,end).unwrap();
        assert!(before.energy_kwh>0.0);
        storage.compact_history(start+Duration::days(46)).unwrap();
        let after=storage.energy_stats(None,end).unwrap();
        assert!((before.energy_kwh-after.energy_kwh).abs()<1e-10);
    }

    #[test]
    fn aggregated_history_returns_average_min_max_and_count() {
        let storage = Storage::open_in_memory().unwrap();
        // Keep both samples deterministically inside the same 60-second
        // aggregation bucket. Using Utc::now() made this test flaky whenever
        // base + 10s crossed a minute boundary.
        let base = DateTime::<Utc>::from_timestamp(1_700_000_040, 0).unwrap();

        storage
            .insert_reading(&reading(
                Component::Total,
                10.0,
                Confidence::Estimated,
                base,
            ))
            .unwrap();
        storage
            .insert_reading(&reading(
                Component::Total,
                20.0,
                Confidence::Estimated,
                base + Duration::seconds(10),
            ))
            .unwrap();

        let points = storage
            .aggregated_since(base - Duration::seconds(1), 60)
            .unwrap();

        let total = points
            .iter()
            .find(|point| point.component == Component::Total)
            .unwrap();

        assert_eq!(total.samples, 2);
        assert_eq!(total.avg_watts, 15.0);
        assert_eq!(total.min_watts, 10.0);
        assert_eq!(total.max_watts, 20.0);
    }
    fn snapshot_at(timestamp: DateTime<Utc>) -> Snapshot {
        Snapshot {
            timestamp,
            results: vec![("cpu".into(), Ok(reading(Component::Cpu, 30.0, Confidence::Measured, timestamp)))],
        }
    }

    #[test]
    fn a_failed_snapshot_rolls_back_all_of_its_readings() {
        let storage = Storage::open_in_memory().unwrap();
        storage.conn.execute_batch(
            r#"CREATE TRIGGER reject_total BEFORE INSERT ON readings
             WHEN NEW.component = '"Total"' BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;"#
        ).unwrap();
        let now = Utc::now();
        assert!(storage.insert_snapshot(&snapshot_at(now)).is_err());
        assert!(storage.readings_since(now - Duration::seconds(1)).unwrap().is_empty());
    }

    #[test]
    fn wal_upgrade_preserves_thirty_days_tariffs_and_energy_across_reopen() {
        use crate::tariffs_fr;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.sqlite");
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap();
        let saved_config;
        let before;
        {
            let mut storage = Storage::open(&path).unwrap();
            // Recreate the former journal mode to exercise upgrading an existing database.
            storage.conn.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get::<_, String>(0)).unwrap();
            let config = tariffs_fr::TariffConfig { enabled: true, ..Default::default() };
            saved_config = serde_json::to_value(tariffs_fr::save(&storage.conn, &config).unwrap()).unwrap();
            for days in [31, 30, 29, 8, 7, 0] {
                assert_eq!(storage.insert_snapshot(&snapshot_at(now - Duration::days(days))).unwrap(), 2);
            }
            for seconds in [0, 60] {
                storage.record_energy(&reading(Component::Total, 30.0, Confidence::Measured, now - Duration::seconds(60 - seconds)), 180).unwrap();
            }
            before = storage.energy_stats(None, now.timestamp()).unwrap().energy_kwh;
        }
        {
            let mut upgraded = Storage::open(&path).unwrap();
            assert_eq!(upgraded.conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0)).unwrap(), "wal");
            assert_eq!(upgraded.readings_since(now - Duration::days(32)).unwrap().len(), 12);
            upgraded.compact_history(now).unwrap();
            let raw = upgraded.readings_since(now - Duration::days(32)).unwrap();
            assert_eq!(raw.len(), 10); // Only the 31-day sample is compacted.
            assert!(raw.iter().all(|r| r.timestamp >= now - Duration::days(30)));
            assert!(raw.iter().any(|r| r.timestamp == now - Duration::days(30)));
            let rolled: i64 = upgraded.conn.query_row("SELECT COUNT(*) FROM history_rollups", [], |r| r.get(0)).unwrap();
            assert_eq!(rolled, 2);
        }
        let reopened = Storage::open(&path).unwrap();
        assert_eq!(reopened.readings_since(now - Duration::days(30)).unwrap().len(), 10);
        assert_eq!(serde_json::to_value(tariffs_fr::load(&reopened.conn).unwrap()).unwrap(), saved_config);
        assert_eq!(reopened.energy_stats(None, now.timestamp()).unwrap().energy_kwh, before);
    }

}
