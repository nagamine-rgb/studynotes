//! Cloudflare R2（S3 互換 API）とのやり取り。署名は AWS Signature Version 4。
//! 使う操作：一覧（ListObjectsV2）・取得・保存（条件付き）・削除。
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Debug)]
pub struct Bucket {
    /// 例 https://<アカウントID>.r2.cloudflarestorage.com
    pub endpoint: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    pub region: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub key: String,
    /// 引用符なしの ETag（1回で保存したものは中身の MD5）
    pub etag: String,
    pub size: u64,
}

#[derive(Debug)]
pub enum PutError {
    /// 条件（If-Match / If-None-Match）が合わなかった：ほかの端末が先に書いた
    Conflict,
    Other(String),
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha256_hex(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut m = HmacSha256::new_from_slice(key).expect("hmac key");
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

/// URI エンコード（RFC 3986 の非予約文字以外）。slash=false なら / も符号化
pub fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 署名済みのヘッダーを作る。headers は（小文字の名前, 値）
pub fn sign(
    b: &Bucket,
    method: &str,
    host: &str,
    canonical_uri: &str,
    query: &[(String, String)],
    headers: &mut Vec<(String, String)>,
    payload_hash: &str,
    amz_date: &str,
) -> String {
    let date = &amz_date[..8];
    headers.push(("host".into(), host.into()));
    headers.push(("x-amz-content-sha256".into(), payload_hash.into()));
    headers.push(("x-amz-date".into(), amz_date.into()));
    headers.sort_by(|a, c| a.0.cmp(&c.0));
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (uri_encode(k, false), uri_encode(v, false))).collect();
    q.sort();
    let canonical_query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed_headers = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical_request = format!("{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
    let scope = format!("{date}/{}/s3/aws4_request", b.region);
    let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", sha256_hex(canonical_request.as_bytes()));
    let k_date = hmac(format!("AWS4{}", b.secret_key).as_bytes(), date.as_bytes());
    let k_region = hmac(&k_date, b.region.as_bytes());
    let k_service = hmac(&k_region, b"s3");
    let k_signing = hmac(&k_service, b"aws4_request");
    let signature = hex(&hmac(&k_signing, to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}", b.access_key)
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&#39;", "'").replace("&amp;", "&")
}

fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let i = s.find(&open)? + open.len();
    let j = s[i..].find(&close)? + i;
    Some(&s[i..j])
}

/// ListObjectsV2 の XML から（オブジェクト一覧, 次のページの印）
pub fn parse_list(xml: &str) -> (Vec<Object>, Option<String>) {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<Contents>") {
        let after = &rest[i + 10..];
        let Some(j) = after.find("</Contents>") else { break };
        let c = &after[..j];
        if let Some(key) = tag(c, "Key") {
            let etag = tag(c, "ETag").map(xml_unescape).unwrap_or_default().trim_matches('"').to_string();
            let size = tag(c, "Size").and_then(|s| s.parse().ok()).unwrap_or(0);
            out.push(Object { key: xml_unescape(key), etag, size });
        }
        rest = &after[j..];
    }
    let truncated = tag(xml, "IsTruncated").map(|v| v == "true").unwrap_or(false);
    let next = if truncated { tag(xml, "NextContinuationToken").map(xml_unescape) } else { None };
    (out, next)
}

pub struct Client {
    b: Bucket,
    http: reqwest::Client,
}

fn now_amz() -> String {
    chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
}

/// 通信そのものの失敗（ネットにつながらない等）を表す印。画面側はこれを見て静かに扱う
pub const OFFLINE: &str = "OFFLINE:";

/// 通信の失敗をわかる言葉にする（URL は出さない）
fn net_reason(e: &reqwest::Error) -> String {
    use std::error::Error as _;
    let mut chain = String::new();
    let mut src = e.source();
    while let Some(s) = src {
        chain = s.to_string();
        src = s.source();
    }
    let kind = if e.is_timeout() {
        "時間内に応答がありません"
    } else if chain.contains("dns") || chain.contains("resolve") || chain.contains("No address") || chain.contains("lookup") {
        "ネットにつながっていません（名前を引けません）"
    } else if e.is_connect() {
        "ネットにつながっていません"
    } else {
        "通信が途中で切れました"
    };
    if chain.is_empty() { kind.to_string() } else { format!("{kind}（{chain}）") }
}

impl Client {
    pub fn new(b: Bucket) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Client { b, http })
    }

    fn host(&self) -> Result<String, String> {
        let u = reqwest::Url::parse(&self.b.endpoint).map_err(|_| "接続先のURLが正しくありません".to_string())?;
        let host = u.host_str().ok_or("接続先のURLが正しくありません")?.to_string();
        Ok(match u.port() {
            Some(p) => format!("{host}:{p}"),
            None => host,
        })
    }

    async fn send(
        &self,
        method: reqwest::Method,
        key: Option<&str>,
        query: Vec<(String, String)>,
        extra: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<reqwest::Response, String> {
        let host = self.host()?;
        let path = match key {
            Some(k) => format!("/{}/{}", uri_encode(&self.b.bucket, false), uri_encode(k, true)),
            None => format!("/{}", uri_encode(&self.b.bucket, false)),
        };
        let payload_hash = sha256_hex(&body);
        let mut headers: Vec<(String, String)> = extra.into_iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
        let auth = sign(&self.b, method.as_str(), &host, &path, &query, &mut headers, &payload_hash, &now_amz());
        let base = self.b.endpoint.trim_end_matches('/');
        let mut url = format!("{base}{path}");
        if !query.is_empty() {
            let q: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", uri_encode(k, false), uri_encode(v, false))).collect();
            url = format!("{url}?{}", q.join("&"));
        }
        // スマホは画面を戻した直後などに一瞬つながらないことがあるので、通信の失敗は少し待って2回までやり直す
        let mut last = String::new();
        for wait in [0u64, 1, 3] {
            if wait > 0 {
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
            let mut rb = self.http.request(method.clone(), url.as_str()).header("authorization", auth.as_str());
            for (k, v) in &headers {
                if k != "host" {
                    rb = rb.header(k.as_str(), v.as_str());
                }
            }
            match rb.body(body.clone()).send().await {
                Ok(r) => return Ok(r),
                Err(e) => last = net_reason(&e),
            }
        }
        Err(format!("{OFFLINE}{last}"))
    }

    async fn fail(resp: reqwest::Response) -> String {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let code = tag(&text, "Code").unwrap_or("");
        let msg = tag(&text, "Message").unwrap_or("");
        match status.as_u16() {
            401 | 403 => format!("Cloudflare に拒否されました（キーか権限が違います）: {code} {msg}"),
            404 if code == "NoSuchBucket" => "バケットが見つかりません。名前を確かめてください".to_string(),
            _ => format!("Cloudflare のエラー（{status}）: {code} {msg}"),
        }
    }

    /// prefix で始まるオブジェクトをすべて
    pub async fn list(&self, prefix: &str) -> Result<Vec<Object>, String> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut q = vec![("list-type".to_string(), "2".to_string()), ("prefix".to_string(), prefix.to_string())];
            if let Some(t) = &token {
                q.push(("continuation-token".to_string(), t.clone()));
            }
            let resp = self.send(reqwest::Method::GET, None, q, vec![], vec![]).await?;
            if !resp.status().is_success() {
                return Err(Self::fail(resp).await);
            }
            let xml = resp.text().await.map_err(|e| e.to_string())?;
            let (objs, next) = parse_list(&xml);
            out.extend(objs);
            match next {
                Some(t) => token = Some(t),
                None => return Ok(out),
            }
        }
    }

    /// 取得（中身, ETag）
    pub async fn get(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, String> {
        let resp = self.send(reqwest::Method::GET, Some(key), vec![], vec![], vec![]).await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(Self::fail(resp).await);
        }
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim_matches('"')
            .to_string();
        let body = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        Ok(Some((body, etag)))
    }

    /// 保存。if_match=Some(etag) ならその版のときだけ、None なら「まだないとき」だけ書く。戻り値は新しい ETag
    pub async fn put(&self, key: &str, body: Vec<u8>, if_match: Option<&str>) -> Result<String, PutError> {
        let cond = match if_match {
            Some(e) => ("if-match".to_string(), format!("\"{e}\"")),
            None => ("if-none-match".to_string(), "*".to_string()),
        };
        let resp = self
            .send(reqwest::Method::PUT, Some(key), vec![], vec![cond, ("content-type".into(), "application/octet-stream".into())], body)
            .await
            .map_err(PutError::Other)?;
        match resp.status().as_u16() {
            200 | 201 => Ok(resp
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .trim_matches('"')
                .to_string()),
            412 | 409 => Err(PutError::Conflict),
            _ => Err(PutError::Other(Self::fail(resp).await)),
        }
    }

    pub async fn delete(&self, key: &str) -> Result<(), String> {
        let resp = self.send(reqwest::Method::DELETE, Some(key), vec![], vec![], vec![]).await?;
        if resp.status().is_success() || resp.status().as_u16() == 404 {
            Ok(())
        } else {
            Err(Self::fail(resp).await)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unreachable_endpoint_is_offline_after_retries() {
        let mut b = aws_example();
        b.endpoint = "http://127.0.0.1:9".into();
        let t = std::time::Instant::now();
        let e = Client::new(b).unwrap().list("x/").await.unwrap_err();
        assert!(e.starts_with(OFFLINE), "{e}");
        assert!(!e.contains("127.0.0.1"), "URL を出さない: {e}");
        assert!(t.elapsed() >= Duration::from_secs(4), "やり直している");
    }

    fn aws_example() -> Bucket {
        Bucket {
            endpoint: "https://examplebucket.s3.amazonaws.com".into(),
            bucket: "examplebucket".into(),
            access_key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            region: "us-east-1".into(),
        }
    }

    // AWS のドキュメントにある署名の例（GET Object・ListObjects）と同じ結果になること
    #[test]
    fn matches_aws_sigv4_examples() {
        let b = aws_example();
        let empty = sha256_hex(b"");
        let mut h = vec![("range".to_string(), "bytes=0-9".to_string())];
        let auth = sign(&b, "GET", "examplebucket.s3.amazonaws.com", "/test.txt", &[], &mut h, &empty, "20130524T000000Z");
        assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{auth}");
        let mut h = vec![];
        let q = vec![("max-keys".to_string(), "2".to_string()), ("prefix".to_string(), "J".to_string())];
        let auth = sign(&b, "GET", "examplebucket.s3.amazonaws.com", "/", &q, &mut h, &empty, "20130524T000000Z");
        assert!(auth.ends_with("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"), "{auth}");
    }

    #[test]
    fn encodes_keys_and_parses_list() {
        assert_eq!(uri_encode("日記/a b+c.md", true), "%E6%97%A5%E8%A8%98/a%20b%2Bc.md");
        let xml = r#"<?xml version="1.0"?><ListBucketResult><IsTruncated>true</IsTruncated>
<Contents><Key>sn/英語/a&amp;b.md</Key><ETag>&quot;abc123&quot;</ETag><Size>42</Size></Contents>
<Contents><Key>sn/b.png</Key><ETag>"def"</ETag><Size>7</Size></Contents>
<NextContinuationToken>tok/=</NextContinuationToken></ListBucketResult>"#;
        let (objs, next) = parse_list(xml);
        assert_eq!(objs, vec![
            Object { key: "sn/英語/a&b.md".into(), etag: "abc123".into(), size: 42 },
            Object { key: "sn/b.png".into(), etag: "def".into(), size: 7 },
        ]);
        assert_eq!(next.as_deref(), Some("tok/="));
    }
}
