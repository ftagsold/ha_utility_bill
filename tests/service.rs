//! Both routers against a real postgres and a small WebDAV server.

use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use ha_utility_bill::{App, api::{Role, router}, storage::Storage};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{collections::HashMap, sync::{Arc, Mutex}};
use tower::ServiceExt;

// ---- webdav ----

#[derive(Default)]
struct Dav {
    files: HashMap<String, Vec<u8>>,
    folders: Vec<String>,
    broken: bool,
}

type Shared = Arc<Mutex<Dav>>;

async fn dav(State(dav): State<Shared>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let body = body.collect().await.unwrap().to_bytes().to_vec();
    let mut dav = dav.lock().unwrap();
    // user:geheim
    if parts.headers.get(header::AUTHORIZATION).map(|v| v.as_bytes()) != Some(b"Basic dXNlcjpnZWhlaW0=") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if dav.broken {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let path = percent_encoding::percent_decode_str(parts.uri.path()).decode_utf8().unwrap().trim_start_matches("/base/").to_string();
    let parent = path.rsplit_once('/').map(|(p, _)| p.to_string());
    let has_parent = parent.is_none_or(|p| dav.folders.contains(&p));
    match parts.method.as_str() {
        "MKCOL" if dav.folders.contains(&path) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
        "MKCOL" if has_parent => {
            dav.folders.push(path);
            StatusCode::CREATED.into_response()
        }
        "PUT" if has_parent && !dav.files.contains_key(&path) => {
            dav.files.insert(path, body);
            StatusCode::CREATED.into_response()
        }
        "GET" => match dav.files.get(&path) {
            Some(data) => data.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        _ => StatusCode::CONFLICT.into_response(),
    }
}

// ---- test bench ----

struct Bench {
    landlord: Router,
    tenant: Router,
    dav: Shared,
    now: Arc<Mutex<DateTime<Utc>>>,
    pool: PgPool,
}

fn jpeg() -> Vec<u8> {
    vec![0xff, 0xd8, 0xff, 1, 2, 3]
}

impl Bench {
    async fn with_token(pool: PgPool, token: &str) -> Self {
        let shared = Shared::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/base", listener.local_addr().unwrap());
        let server = Router::new().fallback(dav).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, server).await });
        let now = Arc::new(Mutex::new("2027-01-10T12:00:00Z".parse().unwrap()));
        let clock = now.clone();
        let app = App {
            pool: pool.clone(),
            storage: Storage::new(&url, "user".into(), token.into()).unwrap(),
            ocr: None,
            ocr_turn: Arc::new(tokio::sync::Semaphore::new(1)),
            now: Arc::new(move || *clock.lock().unwrap()),
        };
        Self { landlord: router(app.clone(), Role::Landlord), tenant: router(app, Role::Tenant), dav: shared, now, pool }
    }

    async fn new(pool: PgPool) -> Self {
        Self::with_token(pool, "geheim").await
    }

    fn at(&self, day: &str) {
        *self.now.lock().unwrap() = format!("{day}T12:00:00Z").parse().unwrap();
    }

    async fn send(&self, role: Role, request: Request<Body>) -> (StatusCode, Vec<u8>) {
        let router = if role == Role::Landlord { &self.landlord } else { &self.tenant };
        let response = router.clone().oneshot(request).await.unwrap();
        (response.status(), response.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn call(&self, role: Role, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(Method::from_bytes(method.as_bytes()).unwrap())
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(if method == "GET" { Body::empty() } else { Body::from(body.to_string()) })
            .unwrap();
        let (status, data) = self.send(role, request).await;
        (status, serde_json::from_slice(&data).unwrap_or(Value::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(Role::Landlord, method, path, body).await;
        assert_eq!(status, 200, "{method} {path}: {value}");
        value
    }

    async fn state(&self, role: Role) -> Value {
        let (status, value) = self.call(role, "GET", "/state", Value::Null).await;
        assert_eq!(status, 200, "{value}");
        value
    }

    async fn read_with(&self, role: Role, meter: i64, kind: &str, value: &str, photo: &[u8]) -> (StatusCode, Value) {
        let mut body = vec![];
        for (name, text) in [("meter", meter.to_string()), ("kind", kind.into()), ("value", value.into())] {
            body.extend(format!("--x\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{text}\r\n").bytes());
        }
        body.extend(b"--x\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"a.jpg\"\r\n\r\n");
        body.extend(photo);
        body.extend(b"\r\n--x--\r\n");
        let request = Request::post("/readings")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
            .header("x-user", "J%C3%B6rg")
            .body(Body::from(body))
            .unwrap();
        let (status, data) = self.send(role, request).await;
        (status, serde_json::from_slice(&data).unwrap())
    }

    async fn ocr(&self, role: Role, meter: i64) -> (StatusCode, Value) {
        let body = format!("--x\r\nContent-Disposition: form-data; name=\"meter\"\r\n\r\n{meter}\r\n--x\r\nContent-Disposition: form-data; name=\"photo\"\r\n\r\nkein bild\r\n--x--\r\n");
        let request = Request::post("/ocr").header(header::CONTENT_TYPE, "multipart/form-data; boundary=x").body(Body::from(body)).unwrap();
        let (status, data) = self.send(role, request).await;
        (status, serde_json::from_slice(&data).unwrap())
    }

    async fn read(&self, role: Role, meter: i64, kind: &str, value: &str) -> (StatusCode, Value) {
        self.read_with(role, meter, kind, value, &jpeg()).await
    }

    async fn push(&self, heating: &str, hot_water: &str, price: &str) {
        self.ok("POST", "/energy", json!({ "price": price, "values": [
            { "source": "heating", "entity": "sensor.h", "value": heating },
            { "source": "hot_water", "entity": "sensor.w", "value": hot_water },
        ] })).await;
    }

    /// Tenant meters, then landlord meters, each cold and warm.
    async fn setup(&self) -> Vec<i64> {
        self.ok("POST", "/setup", json!({
            "tenancy": { "name": "Kim Muster", "lines": ["Weg 1", "12345 Ort"], "salutation": "Guten Tag," },
            "start_on": "2027-01-01", "down_payment": "100",
        })).await;
        self.ok("PUT", "/settings", json!({ "landlord": { "name": "Erika", "lines": ["Weg 1"], "iban": "DE00" } })).await;
        self.ok("PUT", "/entities", json!({ "price": "sensor.p", "heating": ["sensor.h"], "hot_water": ["sensor.w"] })).await;
        let mut meters = vec![];
        for (name, party) in [("Bad / Gäste", "tenant"), ("Küche", "landlord")] {
            let room = self.ok("POST", "/rooms", json!({ "name": name, "party": party, "cold": 0, "warm": 0 })).await["id"].as_i64().unwrap();
            for water in ["cold", "warm"] {
                let meter = self.ok("POST", &format!("/rooms/{room}/meters"), json!({ "water": water, "digits": 5, "decimals": 3 })).await;
                meters.push(meter["id"].as_i64().unwrap());
            }
        }
        meters
    }

    async fn starts(&self, meters: &[i64]) {
        for (m, role) in meters.iter().zip([Role::Tenant, Role::Tenant, Role::Landlord, Role::Landlord]) {
            let (status, value) = self.read(role, *m, "start", "10").await;
            assert_eq!(status, 200, "{value}");
        }
    }

    /// Everything needed for a bill of 2027, which is over.
    async fn ready(&self) -> Vec<i64> {
        let meters = self.setup().await;
        self.starts(&meters).await;
        self.push("1000", "100", "0.30").await;
        self.push("1400", "300", "0.30").await;
        self.at("2028-01-05");
        for (m, value) in meters.iter().zip(["30", "20", "50", "40"]) {
            let (status, v) = self.read(Role::Landlord, *m, "end", value).await;
            assert_eq!(status, 200, "{v}");
        }
        self.ok("PUT", "/period", json!({ "end_on": "2027-12-31", "water_invoice": "700", "paid_override": null })).await;
        meters
    }

    async fn bill(&self) -> Value {
        let period = self.state(Role::Landlord).await["period"]["id"].clone();
        json!({ "period": period, "down_payment": "120", "from": "2028-02-01" })
    }
}

// ---- tests ----

#[sqlx::test]
async fn tenant_reaches_nothing_of_the_landlord(pool: PgPool) {
    let b = Bench::new(pool).await;
    let meters = b.ready().await;
    for (method, path) in [
        ("POST", "/setup"), ("PUT", "/settings"), ("PUT", "/tenancy"), ("POST", "/tenancy"), ("PUT", "/period"),
        ("POST", "/rooms"), ("PUT", "/rooms/1"), ("DELETE", "/rooms/1"), ("POST", "/rooms/1/keep"), ("POST", "/rooms/1/meters"), ("PUT", "/meters/1"),
        ("DELETE", "/meters/1"), ("POST", "/meters/1/swap"), ("POST", "/costs"), ("PUT", "/costs/1"), ("DELETE", "/costs/1"),
        ("POST", "/corrections"), ("DELETE", "/corrections/1"), ("PUT", "/down-payments"), ("POST", "/holds/1"),
        ("POST", "/energy"), ("GET", "/entities"), ("PUT", "/entities"), ("POST", "/bill"), ("GET", "/bill/draft"),
    ] {
        assert_eq!(b.call(Role::Tenant, method, path, json!({})).await.0, 404, "{method} {path}");
    }
    assert_eq!(b.read(Role::Tenant, meters[2], "end", "60").await.0, 404);

    let photo = |state: &Value, party: &str| {
        let meters = state["meters"].as_array().unwrap();
        meters.iter().find(|m| m["party"] == party).unwrap()["readings"][0]["file_id"].as_str().unwrap().to_string()
    };
    let all = b.state(Role::Landlord).await;
    for (party, status) in [("landlord", 404), ("tenant", 200)] {
        let request = Request::get(format!("/files/{}", photo(&all, party))).body(Body::empty()).unwrap();
        assert_eq!(b.send(Role::Tenant, request).await.0, status);
    }
    let own = b.state(Role::Tenant).await;
    assert!(own["meters"].as_array().unwrap().iter().all(|m| m["party"] == "tenant"));
    for key in ["settings", "costs", "rooms", "missing", "holds", "preview"] {
        assert!(own.get(key).is_none(), "{key}");
    }
    assert_eq!(own["down_payment"]["current"], "100");

    b.ok("POST", "/bill", b.bill().await).await;
    let own = b.state(Role::Tenant).await;
    let shown = own["bills"][0]["figures"]["input"]["meters"].as_array().unwrap();
    assert_eq!(shown.len(), 2);
}

#[sqlx::test]
async fn bill_closes_the_period_and_opens_the_next(pool: PgPool) {
    let b = Bench::new(pool).await;
    b.ready().await;
    b.ok("POST", "/costs", json!({ "name": "Müll", "amount": "50", "key": "Personen", "tenant_units": "2", "total_units": "5" })).await;
    let request = b.bill().await;
    let (first, second) = tokio::join!(
        b.call(Role::Landlord, "POST", "/bill", request.clone()),
        b.call(Role::Landlord, "POST", "/bill", request)
    );
    let mut codes = [first.0.as_u16(), second.0.as_u16()];
    codes.sort();
    assert_eq!(codes, [200, 409]);

    let state = b.state(Role::Landlord).await;
    let bills = state["bills"].as_array().unwrap();
    assert_eq!(bills.len(), 1);
    // heating 400 * 0.3, hot water 200 * 0.3 * 10/40, water 700 * 30/100, waste 50 * 2/5
    assert_eq!(bills[0]["figures"]["total"], "365.00");
    assert_eq!(bills[0]["figures"]["paid"], "1200.00");
    // costs of 365 a year, 100 a month is far too much
    assert_eq!(state["estimate"]["verdict"], "too_high");
    assert_eq!(b.state(Role::Tenant).await["estimate"], state["estimate"]);
    assert_eq!(state["period"]["start_on"], "2028-01-01");
    assert_eq!(state["period"]["end_on"], "2028-12-31");
    assert_eq!(state["down_payment"]["current"], "100");
    assert_eq!(state["down_payment"]["next"], json!({ "from": "2028-02-01", "amount": "120" }));
    assert_eq!(state["costs"][0]["amount"], Value::Null);
    for m in state["meters"].as_array().unwrap() {
        assert_eq!(m["readings"].as_array().unwrap().len(), 1);
        assert_eq!(m["readings"][0]["carried"], true);
    }
    assert_eq!(b.dav.lock().unwrap().files.keys().filter(|f| f.ends_with(".pdf")).count(), 1);
    let pdf = Request::get(format!("/bills/{}/pdf", bills[0]["id"])).body(Body::empty()).unwrap();
    let (status, data) = b.send(Role::Tenant, pdf).await;
    assert!(status == 200 && data.starts_with(b"%PDF"));
}

#[sqlx::test]
async fn incomplete_bill_is_refused(pool: PgPool) {
    let b = Bench::new(pool).await;
    let meters = b.ready().await;
    sqlx::query("delete from reading where meter_id = $1 and kind = 'end'").bind(meters[0] as i32).execute(&b.pool).await.unwrap();
    let (status, value) = b.call(Role::Landlord, "POST", "/bill", b.bill().await).await;
    assert_eq!(status, 409);
    assert_eq!(value["error"], "Es fehlt noch: Endstand Bad / Gäste, Kaltwasser (Mieter).");
    b.read(Role::Tenant, meters[0], "end", "30").await;

    let mut past = b.bill().await;
    past["from"] = json!("2028-01-01");
    assert_eq!(b.call(Role::Landlord, "POST", "/bill", past).await.0, 422);
    b.at("2027-12-31");
    assert_eq!(b.call(Role::Landlord, "POST", "/bill", b.bill().await).await.0, 409);
    // a draft is possible and changes nothing
    let r = b.bill().await;
    let path = format!("/bill/draft?period={}&down_payment=120&from=2028-02-01", r["period"]);
    let (status, data) = b.send(Role::Landlord, Request::get(path).body(Body::empty()).unwrap()).await;
    assert!(status == 200 && data.starts_with(b"%PDF"));
    let state = b.state(Role::Landlord).await;
    assert_eq!(state["bills"], json!([]));
    assert_eq!(state["down_payment"]["next"], Value::Null);
}

#[sqlx::test]
async fn storage_outage_changes_nothing(pool: PgPool) {
    let b = Bench::new(pool).await;
    let meters = b.ready().await;
    b.dav.lock().unwrap().broken = true;
    assert_eq!(b.call(Role::Landlord, "POST", "/bill", b.bill().await).await.0, 502);
    assert_eq!(b.read(Role::Tenant, meters[0], "end", "31").await.0, 502);
    let state = b.state(Role::Landlord).await;
    assert_eq!((&state["bills"], &state["period"]["start_on"]), (&json!([]), &json!("2027-01-01")));
    assert_eq!(state["down_payment"]["next"], Value::Null);
    b.dav.lock().unwrap().broken = false;
    assert_eq!(b.call(Role::Landlord, "POST", "/bill", b.bill().await).await.0, 200);
}

#[sqlx::test]
async fn wrong_token_and_lost_files(pool: PgPool) {
    let b = Bench::with_token(pool.clone(), "falsch").await;
    let meters = b.setup().await;
    assert_eq!(b.read(Role::Tenant, meters[0], "start", "1").await.0, 502);

    let b = Bench::new(pool).await;
    let id = b.read(Role::Tenant, meters[0], "start", "1").await.1["file"].as_str().unwrap().to_string();
    let get = || Request::get(format!("/files/{id}")).body(Body::empty()).unwrap();
    assert_eq!(b.send(Role::Tenant, get()).await, (StatusCode::OK, jpeg()));
    b.dav.lock().unwrap().files.values_mut().for_each(|f| f.push(0));
    assert_eq!(b.send(Role::Tenant, get()).await.0, 404);
    b.dav.lock().unwrap().files.clear();
    assert_eq!(b.send(Role::Tenant, get()).await.0, 404);
}

#[sqlx::test]
async fn readings_are_checked(pool: PgPool) {
    let b = Bench::new(pool).await;
    let m = b.setup().await;
    assert_eq!(b.read_with(Role::Tenant, m[0], "start", "10", b"PNG").await.0, 422);
    assert_eq!(b.read(Role::Tenant, m[0], "start", "10.1234").await.0, 422);
    assert_eq!(b.read(Role::Tenant, m[0], "start", "100000").await.0, 422);
    assert_eq!(b.read(Role::Tenant, m[0], "swap_in", "1").await.0, 422);
    assert_eq!(b.read(Role::Tenant, m[0], "start", "10.5").await.0, 200);
    assert_eq!(b.read(Role::Tenant, m[0], "end", "20").await.0, 409); // too early
    b.at("2027-11-30");
    assert_eq!(b.read(Role::Tenant, m[0], "end", "20").await.0, 409);
    b.at("2027-12-01");
    assert_eq!(b.read(Role::Tenant, m[0], "end", "10.4").await.0, 422);
    assert_eq!(b.read(Role::Tenant, m[0], "end", "20").await.0, 200);
    assert_eq!(b.read(Role::Tenant, m[0], "end", "21.5").await.0, 200); // corrected
    assert_eq!(b.read(Role::Tenant, m[0], "start", "22").await.0, 422);
    let versions: i64 = sqlx::query_scalar("select count(*) from reading where kind = 'end'").fetch_one(&b.pool).await.unwrap();
    assert_eq!(versions, 2);
    let state = b.state(Role::Tenant).await;
    assert_eq!(state["meters"][0]["readings"][1]["value"], "21.5");
    assert_eq!(state["meters"][0]["readings"][1]["entered_by"], "Jörg");
    // only harmless names reach the storage
    assert!(b.dav.lock().unwrap().files.keys().all(|f| f.starts_with("2027-01-01_2027-12-31/Fotos/Bad___Gäste_Kaltwasser_") && f.matches('/').count() == 2));
}

#[sqlx::test]
async fn swapped_and_retired_meters(pool: PgPool) {
    let b = Bench::new(pool).await;
    let m = b.setup().await;
    b.starts(&m).await;
    let swap = json!({ "old_end": "15", "new_start": "0", "digits": 5, "decimals": 3 });
    let mut low = swap.clone();
    low["old_end"] = json!("9");
    let path = format!("/meters/{}/swap", m[0]);
    assert_eq!(b.call(Role::Landlord, "POST", &path, low).await.0, 422);
    b.ok("POST", &path, swap).await;
    b.ok("DELETE", &format!("/meters/{}", m[2]), json!({})).await;
    b.push("0", "0", "0.3").await;
    b.at("2028-01-05");
    for (meter, value) in m.iter().zip(["3", "20", "50", "40"]) {
        assert_eq!(b.read(Role::Landlord, *meter, "end", value).await.0, 200);
    }
    b.ok("PUT", "/period", json!({ "end_on": "2027-12-31", "water_invoice": "700" })).await;
    b.ok("POST", "/bill", b.bill().await).await;
    let state = b.state(Role::Landlord).await;
    assert_eq!(state["bills"][0]["figures"]["tenant_water"]["cold"], "8");
    assert_eq!(state["bills"][0]["figures"]["house_water"]["cold"], "48");
    assert_eq!(state["meters"].as_array().unwrap().len(), 3);
}

#[sqlx::test]
async fn electricity_uses_the_price_of_the_moment(pool: PgPool) {
    let b = Bench::new(pool).await;
    b.setup().await;
    b.push("1000", "0", "0.30").await; // starting point
    b.push("1010", "0", "0.30").await;
    b.at("2027-02-10");
    b.push("1030", "0", "0.40").await;
    let e = b.state(Role::Landlord).await["energy"].clone();
    assert_eq!((&e["heating"]["kwh"], &e["heating"]["cost"]), (&json!("30"), &json!("11.00")));
    assert_eq!(e["monthly"], json!({ "2027-01-01": "10", "2027-02-01": "20" }));

    // a glitch to zero disappears on its own
    b.push("0", "0", "0.40").await;
    assert_eq!(b.state(Role::Landlord).await["holds"].as_array().unwrap().len(), 1);
    b.push("1031", "0", "0.40").await;
    let s = b.state(Role::Landlord).await;
    assert_eq!((&s["holds"], &s["energy"]["heating"]["kwh"]), (&json!([]), &json!("31")));

    // a new meter stays held until the landlord decides
    b.push("5", "0", "0.40").await;
    b.push("7", "0", "0.40").await;
    let s = b.state(Role::Landlord).await;
    let hold = &s["holds"][0];
    assert_eq!((&hold["raw"], &hold["last"]), (&json!("7"), &json!("1031")));
    b.ok("POST", &format!("/holds/{}", hold["id"]), json!({ "kwh": "7" })).await;
    b.push("8", "0", "0.40").await;
    let s = b.state(Role::Landlord).await;
    assert_eq!((&s["holds"], &s["energy"]["heating"]["kwh"]), (&json!([]), &json!("39")));
}

#[sqlx::test]
async fn new_tenants_see_nothing_of_the_old_ones(pool: PgPool) {
    let b = Bench::new(pool).await;
    let m = b.ready().await;
    let old_photo = b.state(Role::Tenant).await["meters"][0]["readings"][1]["file_id"].as_str().unwrap().to_string();
    let form = json!({ "tenancy": { "name": "Neu", "lines": ["Weg 1"], "salutation": "Hallo," }, "down_payment": "90" });
    assert_eq!(b.call(Role::Landlord, "POST", "/tenancy", form.clone()).await.0, 409);
    b.ok("POST", "/bill", b.bill().await).await;
    let bill = b.state(Role::Landlord).await["bills"][0]["id"].clone();
    b.ok("POST", "/tenancy", form).await;

    let own = b.state(Role::Tenant).await;
    assert_eq!(own["bills"], json!([]));
    assert_eq!(own["energy"]["hot_water"]["share"], Value::Null);
    assert_eq!(own["estimate"], Value::Null);
    assert_eq!(own["down_payment"]["current"], "90");
    assert_eq!(own["down_payment"]["next"], Value::Null);
    assert_eq!(own["meters"][0]["readings"][0]["file_id"], Value::Null);
    for path in [format!("/files/{old_photo}"), format!("/bills/{bill}/pdf")] {
        assert_eq!(b.send(Role::Tenant, Request::get(path).body(Body::empty()).unwrap()).await.0, 404);
    }

    // no comparison with somebody else
    b.push("1500", "350", "0.3").await;
    b.at("2029-01-05");
    for (meter, value) in m.iter().zip(["40", "30", "60", "50"]) {
        assert_eq!(b.read(Role::Landlord, *meter, "end", value).await.0, 200);
    }
    b.ok("PUT", "/period", json!({ "end_on": "2028-12-31", "water_invoice": "700" })).await;
    let mut request = b.bill().await;
    request["from"] = json!("2029-02-01");
    b.ok("POST", "/bill", request).await;
    let all = b.state(Role::Landlord).await;
    assert_eq!(all["bills"].as_array().unwrap().len(), 2);
    assert_eq!(all["bills"][0]["comparison"], Value::Null);
}

#[sqlx::test]
async fn ocr_never_blocks_the_entry(pool: PgPool) {
    let b = Bench::new(pool).await;
    let m = b.setup().await;
    // neither a missing model nor an unreadable photo is an error
    assert_eq!(b.ocr(Role::Tenant, m[0]).await, (StatusCode::OK, json!({ "value": null })));
    assert_eq!(b.ocr(Role::Tenant, m[2]).await.0, 404);
}

#[sqlx::test]
async fn rooms_have_any_number_of_meters(pool: PgPool) {
    let b = Bench::new(pool).await;
    b.setup().await;
    let labels = async |room: i64| -> Vec<String> {
        let state = b.state(Role::Landlord).await;
        let meters = state["meters"].as_array().unwrap().clone();
        meters.iter().filter(|m| m["room_id"] == room).map(|m| m["label"].as_str().unwrap().to_string()).collect()
    };
    let room = async |extra: Value| -> i64 {
        let mut form = json!({ "name": "Raum", "party": "tenant" });
        form.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        b.ok("POST", "/rooms", form).await["id"].as_i64().unwrap()
    };
    assert_eq!(labels(room(json!({})).await).await, ["Kaltwasser", "Warmwasser"]);
    assert_eq!(labels(room(json!({ "warm": 0 })).await).await, ["Kaltwasser"]);
    let big = room(json!({ "cold": 2 })).await;
    assert_eq!(labels(big).await, ["Kaltwasser 1", "Kaltwasser 2", "Warmwasser"]);

    let third = b.ok("POST", &format!("/rooms/{big}/meters"), json!({ "water": "cold", "digits": 5, "decimals": 3, "name": "Waschmaschine" })).await["id"].clone();
    assert_eq!(labels(big).await, ["Kaltwasser 1", "Kaltwasser 2", "Kaltwasser Waschmaschine", "Warmwasser"]);
    // never read: gone at once
    b.ok("DELETE", &format!("/meters/{third}"), json!({})).await;
    assert_eq!(labels(big).await.len(), 3);
    b.ok("DELETE", &format!("/rooms/{big}"), json!({})).await;
    assert_eq!(labels(big).await.len(), 0);
}

#[sqlx::test]
async fn rooms_are_removed_after_one_last_bill(pool: PgPool) {
    let b = Bench::new(pool).await;
    b.ready().await;
    let before = b.state(Role::Landlord).await;
    let room = before["meters"][0]["room_id"].clone();
    let total = before["preview"]["figures"]["total"].clone();
    b.ok("DELETE", &format!("/rooms/{room}"), json!({})).await;
    let state = b.state(Role::Landlord).await;
    assert_eq!((&state["rooms"][0]["retired"], &state["preview"]["figures"]["total"]), (&json!(true), &total));
    // changed my mind, and back again
    b.ok("POST", &format!("/rooms/{room}/keep"), json!({})).await;
    let state = b.state(Role::Landlord).await;
    assert!(state["meters"].as_array().unwrap().iter().all(|m| m["retired"] == false) && state["rooms"][0]["retired"] == false);
    b.ok("DELETE", &format!("/rooms/{room}"), json!({})).await;

    b.ok("POST", "/bill", b.bill().await).await;
    let state = b.state(Role::Landlord).await;
    assert_eq!(state["bills"][0]["figures"]["total"], total);
    assert_eq!((state["rooms"].as_array().unwrap().len(), state["meters"].as_array().unwrap().len()), (1, 2));
}

#[sqlx::test]
async fn rooms_are_removed_at_once(pool: PgPool) {
    let b = Bench::new(pool).await;
    let m = b.ready().await;
    // in an old bill, so it must stay there
    b.ok("POST", "/bill", b.bill().await).await;
    let state = b.state(Role::Landlord).await;
    let room = state["meters"][0]["room_id"].clone();
    let bill = state["bills"][0].clone();
    b.ok("DELETE", &format!("/rooms/{room}?now=true"), json!({})).await;
    let state = b.state(Role::Landlord).await;
    assert_eq!((state["rooms"].as_array().unwrap().len(), state["meters"].as_array().unwrap().len()), (1, 2));
    assert_eq!(state["bills"][0], bill);
    let kept: i64 = sqlx::query_scalar("select count(*) from reading where meter_id = $1").bind(m[0] as i32).fetch_one(&b.pool).await.unwrap();
    assert!(kept > 0);
    assert_eq!(b.call(Role::Landlord, "DELETE", &format!("/rooms/{room}?now=true"), json!({})).await.0, 404);

    // never billed: gone for good, readings included
    let room = b.ok("POST", "/rooms", json!({ "name": "Irrtum", "party": "landlord" })).await["id"].clone();
    let meter = b.state(Role::Landlord).await["meters"].as_array().unwrap().iter().find(|x| x["room_id"] == room).unwrap()["id"].as_i64().unwrap();
    assert_eq!(b.read(Role::Landlord, meter, "start", "5").await.0, 200);
    b.ok("DELETE", &format!("/meters/{meter}?now=true"), json!({})).await;
    assert!(b.state(Role::Landlord).await["meters"].as_array().unwrap().iter().all(|x| x["id"] != meter));
    b.ok("DELETE", &format!("/rooms/{room}?now=true"), json!({})).await;
    let left: i64 = sqlx::query_scalar("select count(*) from room where name = 'Irrtum'").fetch_one(&b.pool).await.unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test]
async fn entities_are_chosen_in_the_panel(pool: PgPool) {
    let b = Bench::new(pool).await;
    b.setup().await;
    let push = async |values: Value| b.ok("POST", "/energy", json!({ "price": "30", "price_unit": "ct/kWh", "values": values })).await;
    let heating = async || b.state(Role::Landlord).await["energy"]["heating"].clone();
    let h = |entity: &str, value: &str, unit: &str| json!({ "source": "heating", "entity": entity, "value": value, "unit": unit });

    // two meters in different units add up, an unknown one and a wrong unit are ignored
    let two = json!({ "price": "sensor.p", "heating": ["sensor.h", "sensor.rod"], "hot_water": ["sensor.w"] });
    b.ok("PUT", "/entities", two.clone()).await;
    push(json!([h("sensor.h", "100", "kWh"), h("sensor.rod", "5000", "Wh"), h("sensor.other", "0", "kWh")])).await;
    push(json!([h("sensor.h", "110", "kWh"), h("sensor.rod", "7000", "Wh"), h("sensor.other", "90", "kWh")])).await;
    push(json!([h("sensor.h", "400", "m³")])).await;
    assert_eq!(heating().await, json!({ "kwh": "12.000", "cost": "3.60" }));

    // dropped and chosen again: what happened in between is not billed
    let mut one = two.clone();
    one["heating"] = json!(["sensor.h"]);
    b.ok("PUT", "/entities", one.clone()).await;
    push(json!([h("sensor.rod", "9000", "Wh")])).await;
    b.ok("PUT", "/entities", two.clone()).await;
    push(json!([h("sensor.rod", "50000", "Wh")])).await;
    assert_eq!(heating().await["kwh"], "12.000");
    push(json!([h("sensor.rod", "51000", "Wh")])).await;
    assert_eq!(heating().await["kwh"], "13.000");

    // the same meter twice would be billed twice
    let mut twice = two.clone();
    twice["hot_water"] = json!(["sensor.h"]);
    assert_eq!(b.call(Role::Landlord, "PUT", "/entities", twice).await.0, 422);
    assert_eq!(b.call(Role::Landlord, "PUT", "/entities", json!({ "price": "nonsense" })).await.0, 422);

    // the address does not touch the entities, and the other way round
    b.ok("PUT", "/settings", json!({ "landlord": { "name": "Neu", "lines": [], "iban": "" } })).await;
    let s = b.state(Role::Landlord).await;
    assert_eq!((&s["settings"]["landlord"]["name"], &s["settings"]["entities"]["heating"]), (&json!("Neu"), &json!(["sensor.h", "sensor.rod"])));
    b.ok("PUT", "/entities", json!({})).await;
    let s = b.state(Role::Landlord).await;
    assert_eq!(s["settings"]["landlord"]["name"], "Neu");
    for name in ["Strompreis", "Stromzähler der Heizung", "Stromzähler des Warmwassers"] {
        assert!(s["missing"].as_array().unwrap().contains(&json!(format!("{name} in den Einstellungen"))), "{name}");
    }
}
