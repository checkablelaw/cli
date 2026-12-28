use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tiny_http::{Method, Request, Response, Server};

const CONTRACT: &str = "checkablelaw.finding-receipt/0.1-draft";
struct Held {
    owner: &'static str,
    content: Value,
    receipt: Value,
}

pub fn serve(server: &Server, closed: bool) {
    let mut held = Vec::new();
    while let Ok(mut req) = server.recv() {
        let (status, body) = answer(&mut req, closed, &mut held);
        let mut response = Response::from_string(body.to_string()).with_status_code(status);
        response.add_header("Content-Type: application/json".parse::<tiny_http::Header>().unwrap());
        if status == 307 {
            response.add_header("Location: /v1/submissions".parse::<tiny_http::Header>().unwrap());
        }
        req.respond(response).unwrap();
    }
}

fn answer(req: &mut Request, closed: bool, held: &mut Vec<Held>) -> (u16, Value) {
    let refuse = |status, error: &str| {
        (
            status,
            json!({"contract":CONTRACT,"outcome":"refused","error":error,"message":"Refused."}),
        )
    };
    if req.method() == &Method::Get && req.url() == "/state" {
        return (200, json!({"held":held.len()}));
    }
    if req.url() == "/moved/v1/submissions" {
        return (307, Value::Null);
    }
    if closed {
        return refuse(503, "intake_closed");
    }
    let header = |name: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map_or("", |h| h.value.as_str())
    };
    let owner = match header("Authorization") {
        "Bearer ada-token" => "ada",
        "Bearer ben-token" => "ben",
        "Bearer ada-read-token" if req.method() == &Method::Get => "ada",
        "Bearer ada-read-token" => return refuse(403, "missing_scope"),
        _ => return refuse(401, "unauthenticated"),
    };
    let mine = || held.iter().filter(|h| h.owner == owner);
    if req.method() == &Method::Get {
        let id = req.url().strip_prefix("/v1/submissions/");
        return mine()
            .find(|h| h.receipt["receipt"].as_str() == id)
            .map_or_else(|| refuse(404, "not_found"), |h| (200, h.receipt.clone()));
    }
    if req.method() != &Method::Post || req.url() != "/v1/submissions" {
        return refuse(404, "not_found");
    }
    if header("Content-Type") != "application/json" {
        return refuse(415, "unsupported_media_type");
    }
    let mut body: Value = serde_json::from_reader(req.as_reader()).unwrap();
    let mut content = body["submission"].take();
    // The draft admits only ASCII keys and integers. Sort recursively, independently of the CLI canonicaliser.
    content.sort_all_objects();
    let confirmed = format!("sha256:{:x}", Sha256::digest(content.to_string().as_bytes()));
    if body["confirmed"] != confirmed {
        return refuse(422, "confirmation_mismatch");
    }
    let id = content.as_object_mut().unwrap().remove("submission_id").unwrap();
    if mine().any(|h| h.receipt["submission_id"] == id && h.content != content) {
        return refuse(409, "submission_conflict");
    }
    if let Some(h) = mine().find(|h| h.content == content) {
        return (200, h.receipt.clone());
    }
    if content["source"]["release"] != "0.2.0" {
        return refuse(422, "unknown_release");
    }
    let receipt = json!({"contract":CONTRACT,"outcome":"received","receipt":format!("01test{:020}",held.len()+1),
        "submission_id":id,"confirmed":confirmed,"received_at":"2026-12-22T17:00:00Z","test":true,"fictional":true,"visibility":"private"});
    held.push(Held {
        owner,
        content,
        receipt: receipt.clone(),
    });
    (201, receipt)
}
