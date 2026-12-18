use facets_core::compare::Count;
use facets_core::requests::FacetRequest;
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

/// The error can move between threads, because E4 sends requests from several tasks.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, BoxError>;

/// Qdrant stopped a request because it ran past its time limit.
#[derive(Debug)]
pub struct TimedOut;

impl std::fmt::Display for TimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Qdrant stopped the request: time limit reached")
    }
}

impl std::error::Error for TimedOut {}

pub fn is_timeout(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<TimedOut>().is_some()
}

/// Time limit for building one index, in seconds.
const INDEX_TIMEOUT_SECS: u64 = 600;
/// Longer than any time limit we send to Qdrant, so Qdrant always answers first.
const CLIENT_TIMEOUT_SECS: u64 = 700;

/// The `time` field of a response, which Qdrant gives in seconds as a float.
fn server_micros(answer: &Value) -> u64 {
    (answer["time"].as_f64().unwrap() * 1_000_000.0).round() as u64
}

/// What a facet request gives back.
pub struct FacetAnswer {
    pub counts: Vec<Count>,
    /// The time Qdrant says it spent, from the `time` field of the response.
    pub server_micros: u64,
}

/// What a search gives back.
pub struct SearchAnswer {
    /// The payload of each result, nearest first. A result without the asked fields has a null payload.
    pub payloads: Vec<Value>,
    /// The time Qdrant says it spent, from the `time` field of the response.
    pub server_micros: u64,
}

/// A thin client for the Qdrant REST API. It only sends requests.
#[derive(Clone)]
pub struct Qdrant {
    http: reqwest::Client,
    url: String,
    api_key: Option<String>,
}

impl Qdrant {
    pub fn new(url: String, api_key: Option<String>) -> Qdrant {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(CLIENT_TIMEOUT_SECS))
            .build()
            .unwrap();
        Qdrant { http, url, api_key }
    }

    async fn send_text(&self, method: Method, path: &str, body: Option<Value>) -> Result<String> {
        let mut request = self.http.request(method, format!("{}{path}", self.url));
        if let Some(key) = &self.api_key {
            request = request.header("api-key", key);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;
        // Qdrant says "timed out". The Cloud gateway answers 504 when it gives up first.
        let gateway_gave_up = status.as_u16() == 504;
        if !status.is_success() && (gateway_gave_up || text.contains("timed out")) {
            return Err(Box::new(TimedOut));
        }
        if !status.is_success() {
            return Err(format!("Qdrant answered {status} on {path}: {text}").into());
        }
        Ok(text)
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let text = self.send_text(method, path, body).await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Cluster metrics in Prometheus text. Only Qdrant Cloud has this endpoint.
    pub async fn sys_metrics(&self) -> Result<String> {
        self.send_text(Method::GET, "/sys_metrics", None).await
    }

    /// The memory the node reports in its telemetry: (allocated bytes, resident bytes).
    /// The default level of detail leaves the memory out, so we ask for level 1.
    pub async fn memory(&self) -> Result<(u64, u64)> {
        let answer = self
            .send(Method::GET, "/telemetry?details_level=1", None)
            .await?;
        let memory = &answer["result"]["memory"];
        let allocated = memory["allocated_bytes"].as_u64();
        let resident = memory["resident_bytes"].as_u64();
        match (allocated, resident) {
            (Some(allocated), Some(resident)) => Ok((allocated, resident)),
            _ => Err("telemetry has no memory numbers".into()),
        }
    }

    pub async fn version(&self) -> Result<String> {
        let answer = self.send(Method::GET, "/", None).await?;
        Ok(answer["version"].as_str().unwrap().to_string())
    }

    pub async fn collection_exists(&self, name: &str) -> Result<bool> {
        let answer = self
            .send(Method::GET, &format!("/collections/{name}/exists"), None)
            .await?;
        Ok(answer["result"]["exists"].as_bool().unwrap())
    }

    /// The names of all collections on the cluster.
    pub async fn list_collections(&self) -> Result<Vec<String>> {
        let answer = self.send(Method::GET, "/collections", None).await?;
        let mut names = Vec::new();
        for collection in answer["result"]["collections"].as_array().unwrap() {
            names.push(collection["name"].as_str().unwrap().to_string());
        }
        names.sort();
        Ok(names)
    }

    pub async fn delete_collection(&self, name: &str) -> Result<()> {
        self.send(Method::DELETE, &format!("/collections/{name}"), None)
            .await?;
        Ok(())
    }

    /// A collection with no vectors. Strict mode is off, so facet limits are not capped.
    pub async fn create_collection(&self, name: &str) -> Result<()> {
        let body = json!({ "vectors": {}, "strict_mode_config": { "enabled": false } });
        self.send(Method::PUT, &format!("/collections/{name}"), Some(body))
            .await?;
        Ok(())
    }

    /// A collection with one unnamed vector per point, compared by cosine similarity.
    pub async fn create_vector_collection(&self, name: &str, size: usize) -> Result<()> {
        let body = json!({
            "vectors": { "size": size, "distance": "Cosine" },
            "strict_mode_config": { "enabled": false },
        });
        self.send(Method::PUT, &format!("/collections/{name}"), Some(body))
            .await?;
        Ok(())
    }

    /// The nearest points to the vector. Only the listed payload fields come back.
    pub async fn search(
        &self,
        name: &str,
        vector: &[f32],
        limit: usize,
        fields: &[String],
        timeout_secs: u64,
    ) -> Result<SearchAnswer> {
        let body = json!({
            "query": vector,
            "limit": limit,
            "with_payload": fields,
            "with_vector": false,
        });
        let path = format!("/collections/{name}/points/query?timeout={timeout_secs}");
        let answer = self.send(Method::POST, &path, Some(body)).await?;
        let mut payloads = Vec::new();
        for point in answer["result"]["points"].as_array().unwrap() {
            payloads.push(point["payload"].clone());
        }
        Ok(SearchAnswer {
            payloads,
            server_micros: server_micros(&answer),
        })
    }

    /// Returns the time Qdrant says it spent, in microseconds.
    pub async fn create_keyword_index(&self, name: &str, field: &str) -> Result<u64> {
        let body = json!({ "field_name": field, "field_schema": "keyword" });
        let path = format!("/collections/{name}/index?wait=true&timeout={INDEX_TIMEOUT_SECS}");
        let answer = self.send(Method::PUT, &path, Some(body)).await?;
        Ok(server_micros(&answer))
    }

    /// Returns the time Qdrant says it spent, in microseconds.
    pub async fn upsert(&self, name: &str, points: Vec<Value>) -> Result<u64> {
        let path = format!("/collections/{name}/points?wait=true");
        let answer = self
            .send(Method::PUT, &path, Some(json!({ "points": points })))
            .await?;
        Ok(server_micros(&answer))
    }

    /// Sets the same payload on the listed points. Other fields of those points stay as they are.
    /// Returns the time Qdrant says it spent, in microseconds.
    pub async fn set_payload(&self, name: &str, ids: &[usize], payload: Value) -> Result<u64> {
        let path = format!("/collections/{name}/points/payload?wait=true");
        let body = json!({ "payload": payload, "points": ids });
        let answer = self.send(Method::POST, &path, Some(body)).await?;
        Ok(server_micros(&answer))
    }

    /// The fields that already have a payload index.
    pub async fn indexed_fields(&self, name: &str) -> Result<Vec<String>> {
        let answer = self
            .send(Method::GET, &format!("/collections/{name}"), None)
            .await?;
        let schema = answer["result"]["payload_schema"].as_object().unwrap();
        Ok(schema.keys().cloned().collect())
    }

    /// The collection status: "green", "yellow", "grey" or "red".
    pub async fn status(&self, name: &str) -> Result<String> {
        let answer = self
            .send(Method::GET, &format!("/collections/{name}"), None)
            .await?;
        Ok(answer["result"]["status"].as_str().unwrap().to_string())
    }

    /// Each hit comes back as a Count whose tag is the raw facet value.
    pub async fn facet(
        &self,
        name: &str,
        request: &FacetRequest,
        timeout_secs: u64,
    ) -> Result<FacetAnswer> {
        let mut must = Vec::new();
        for filter in &request.filters {
            must.push(json!({ "key": filter.field, "match": { "value": filter.value } }));
        }
        let body = json!({
            "key": request.field,
            "filter": { "must": must },
            "limit": request.limit,
            "exact": request.exact,
        });
        let path = format!("/collections/{name}/facet?timeout={timeout_secs}");
        let answer = self.send(Method::POST, &path, Some(body)).await?;
        let mut counts = Vec::new();
        for hit in answer["result"]["hits"].as_array().unwrap() {
            counts.push(Count {
                tag: hit["value"].as_str().unwrap().to_string(),
                count: hit["count"].as_u64().unwrap(),
            });
        }
        let server_micros = server_micros(&answer);
        Ok(FacetAnswer {
            counts,
            server_micros,
        })
    }
}
