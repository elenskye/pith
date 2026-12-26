//! 合成的网页和文件（原是 v0.3 事实调查的夹具，虚构的「示例市」）：模拟模式（开发版、测试）下取网页取到的就是它们
//! （`net::Fixtures`），测试也用这里生成的 PDF、XLSX。和 `research_engine::fixture` 是同一批来源；HTML、CSV 是文件
//! （`src-tauri/fixtures/web/`），XLSX 和 PDF 在这里用代码生成。`server` 是测试用的本地假服务器。

#[cfg(test)]
pub mod server;

use engine_word::package::Package;
use research_engine::fixture::{self, MISSING, SCANNED};

/// 假服务器 / 模拟下载给出的一份回复
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

/// 模拟搜索接口的回复（可带响应头，如 OpenAlex 的费用头）
#[derive(Clone, Debug, PartialEq)]
pub struct ApiRaw {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, &'static str)>,
    pub body: Vec<u8>,
}

fn json_ok(v: serde_json::Value, headers: Vec<(&'static str, &'static str)>) -> ApiRaw {
    ApiRaw { status: 200, content_type: "application/json; charset=utf-8", headers, body: serde_json::to_vec(&v).unwrap_or_default() }
}

/// 模拟模式（开发版、测试）下答 Parallel、DeepSeek、百度千帆、OpenAlex 的搜索与取页后备接口。
/// 网址不是这几家的接口时返回 None，由调用方按合成网页处理。
pub fn api(url: &str, body: Option<&[u8]>) -> Option<ApiRaw> {
    use serde_json::json;
    let rest = url.split_once("://").map(|(_, r)| r)?;
    let (host, path_and_query) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
    match (host, path) {
        ("api.deepseek.com", "/v1/tools/search") => Some(json_ok(
            json!({
                "results": [
                    {
                        "title": "示例市 2024 年国民经济和社会发展统计公报",
                        "url": "https://fixture.example.invalid/stats/bulletin-2024.html",
                        "summary": "2024 年示例市城镇调查失业率平均为 5.1%，其中 16–24 岁青年调查失业率全年均值 15.7%（不含在校生），比上年下降 1.3 个百分点。",
                        "date": "2025-02-28",
                        "site_name": "示例市统计局",
                        "rerank_score": 2.86
                    },
                    {
                        "title": "示例市 2024 年就业结构与重点群体情况",
                        "url": "https://fixture.example.invalid/stats/sample-city-2024.html",
                        "summary": "全年新增城镇就业 18.4 万人，高校毕业生就业去向落实率保持平稳，服务业吸纳就业比重继续提升。",
                        "date": "2025-03-05",
                        "site_name": "示例市统计局",
                        "rerank_score": 2.41
                    },
                    {
                        "title": "示例日报：2024 年统计公报重点指标解读",
                        "url": "https://fixture.example.invalid/news/daily-relay.html",
                        "summary": "专家解读示例市 2024 年劳动力市场数据，指出青年就业口径调整后更能反映非在校群体的真实求职压力。",
                        "date": "2025-03-02",
                        "site_name": "示例日报",
                        "rerank_score": 2.05
                    }
                ]
            }),
            Vec::new(),
        )),
        ("api.deepseek.com", "/v1/tools/fetch") => {
            let req_url = body.and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok()).and_then(|v| v["url"].as_str().map(str::to_string)).unwrap_or_default();
            Some(json_ok(
                json!({
                    "title": "示例市 2024 年国民经济和社会发展统计公报",
                    "content": format!("# 示例市 2024 年国民经济和社会发展统计公报\n\n来源：{req_url}\n\n2024 年示例市城镇调查失业率平均为 5.1%，16–24 岁青年调查失业率全年均值 15.7%。")
                }),
                Vec::new(),
            ))
        }
        ("api.parallel.ai", "/v1/search") => Some(json_ok(
            json!({
                "search_id": "mock-parallel-1",
                "results": [
                    {
                        "title": "Example City 2024 Statistical Bulletin",
                        "url": "https://fixture.example.invalid/stats/bulletin-2024.html",
                        "excerpts": ["In 2024, Example City recorded an average urban surveyed unemployment rate of 5.1%, with youth unemployment (ages 16–24, excluding students) at 15.7%."],
                        "publish_date": "2025-02-28"
                    },
                    {
                        "title": "Example City H1 2025 Labour Market Update",
                        "url": "https://fixture.example.invalid/stats/h1-2025.html",
                        "excerpts": ["First-half 2025 figures show steady hiring in services and advanced manufacturing across Example City."],
                        "publish_date": "2025-07-18"
                    },
                    {
                        "title": "Example City Youth Employment Survey 2024",
                        "url": "https://fixture.example.invalid/survey/youth-survey-2024.pdf",
                        "excerpts": ["Household and graduate survey covering 12,000 respondents on job search duration and first-job wages."],
                        "publish_date": "2024-11-15"
                    }
                ],
                "usage": [{ "name": "sku_search", "count": 1 }]
            }),
            Vec::new(),
        )),
        ("api.parallel.ai", "/v1/extract") => {
            let urls: Vec<String> = body
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
                .and_then(|v| v["urls"].as_array().cloned())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            let results: Vec<serde_json::Value> = urls
                .iter()
                .map(|u| {
                    json!({
                        "url": u,
                        "title": "Example City 2024 Statistical Bulletin",
                        "full_content": format!("# Example City 2024 Statistical Bulletin\n\nExtracted via Parallel for {u}.\n\nUrban surveyed unemployment averaged 5.1% in 2024.")
                    })
                })
                .collect();
            Some(json_ok(
                json!({
                    "results": results,
                    "errors": [],
                    "usage": [{ "name": "sku_extract", "count": urls.len().max(1) }]
                }),
                Vec::new(),
            ))
        }
        ("qianfan.baidubce.com", "/v2/ai_search/web_search") => Some(json_ok(
            json!({
                "request_id": "mock-qianfan-1",
                "references": [
                    {
                        "title": "示例日报：示例市 2024 年统计公报重点解读",
                        "url": "https://fixture.example.invalid/news/daily-relay.html",
                        "content": "2024 年示例市就业形势总体稳定，城镇调查失业率 5.1%，青年群体统计口径优化。",
                        "date": "2025-03-02",
                        "website": "示例日报",
                        "rerank_score": 0.92
                    },
                    {
                        "title": "示例市 2025 年上半年经济与就业简报",
                        "url": "https://fixture.example.invalid/stats/h1-2025.html",
                        "content": "2025 年上半年示例市新发布岗位平稳增长，重点行业用工需求回暖。",
                        "date": "2025-07-18",
                        "website": "示例市统计局",
                        "rerank_score": 0.85
                    }
                ]
            }),
            Vec::new(),
        )),
        ("api.openalex.org", path) if path == "/works" || path.starts_with("/works/") => {
            let per_page: usize = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("per_page=").and_then(|v| v.parse().ok()))
                .unwrap_or(10);
            let mut works = vec![
                json!({
                    "id": "https://openalex.org/W4390000001",
                    "doi": "https://doi.org/10.1234/example.2024.001",
                    "title": "Youth Unemployment Measurement and Statistical Definitions in Urban Labour Markets",
                    "publication_year": 2024,
                    "authorships": [
                        { "author": { "display_name": "Lin Wei" }, "institutions": [{ "display_name": "Example University" }] },
                        { "author": { "display_name": "Chen Mei" }, "institutions": [{ "display_name": "Institute of Labour Studies" }] }
                    ],
                    "primary_location": { "source": { "display_name": "Journal of Comparative Labour Economics" } },
                    "biblio": { "volume": "42", "issue": "3", "first_page": "215", "last_page": "244" },
                    "abstract_inverted_index": {
                        "We": [0], "examine": [1], "how": [2], "excluding": [3], "enrolled": [4], "students": [5],
                        "changes": [6], "measured": [7], "youth": [8], "unemployment": [9], "rates": [10],
                        "across": [11], "urban": [12], "surveys.": [13]
                    },
                    "type": "article",
                    "language": "en",
                    "cited_by_count": 38,
                    "referenced_works_count": 46,
                    "open_access": { "oa_url": "https://fixture.example.invalid/survey/youth-survey-2024.pdf" },
                    "has_content": { "pdf": true },
                    "content_urls": { "pdf": "https://content.openalex.org/works/W4390000001.pdf" },
                    "primary_topic": { "display_name": "Labour Market Statistics" }
                }),
                json!({
                    "id": "https://openalex.org/W4390000002",
                    "doi": "https://doi.org/10.1234/example.2023.042",
                    "title": "Division of Labour, Market Extent, and Urban Service Employment",
                    "publication_year": 2023,
                    "authorships": [
                        { "author": { "display_name": "Alice Smith" }, "institutions": [{ "display_name": "Glasgow Economic Institute" }] }
                    ],
                    "primary_location": { "source": { "display_name": "Economic History Review" } },
                    "biblio": { "volume": "76", "issue": "2", "first_page": "101", "last_page": "129" },
                    "abstract_inverted_index": {
                        "Market": [0], "size": [1], "shapes": [2], "specialization": [3], "and": [4], "urban": [5], "employment": [6], "dynamics.": [7]
                    },
                    "type": "article",
                    "language": "en",
                    "cited_by_count": 64,
                    "referenced_works_count": 52,
                    "open_access": { "oa_url": "https://fixture.example.invalid/stats/sample-city-2024.html" },
                    "has_content": { "pdf": false },
                    "primary_topic": { "display_name": "Economic History" }
                }),
                json!({
                    "id": "https://openalex.org/W4390000003",
                    "doi": "https://doi.org/10.1234/example.2025.009",
                    "title": "Post-Pandemic Graduate Transitions in East Asian Cities",
                    "publication_year": 2025,
                    "authorships": [
                        { "author": { "display_name": "Kenji Sato" }, "institutions": [{ "display_name": "Tokyo Urban Research Center" }] },
                        { "author": { "display_name": "Zhang Hao" }, "institutions": [{ "display_name": "Example University" }] }
                    ],
                    "primary_location": { "source": { "display_name": "Asian Economic Policy Review" } },
                    "biblio": { "volume": "20", "issue": "1", "first_page": "55", "last_page": "78" },
                    "abstract_inverted_index": {
                        "Panel": [0], "evidence": [1], "on": [2], "university": [3], "graduates": [4], "entering": [5], "formal": [6], "urban": [7], "jobs.": [8]
                    },
                    "type": "article",
                    "language": "en",
                    "cited_by_count": 12,
                    "referenced_works_count": 39,
                    "open_access": {},
                    "has_content": { "pdf": false },
                    "primary_topic": { "display_name": "Higher Education and Employment" }
                }),
            ];
            if let Some(id) = path.strip_prefix("/works/") {
                let id = crate::protocol::decoded(id);
                let found = works.into_iter().find(|w| {
                    w["id"].as_str().is_some_and(|u| u.ends_with(&format!("/{id}")))
                        || w["doi"].as_str().is_some_and(|u| id.strip_prefix("doi:").is_some_and(|d| u.strip_prefix("https://doi.org/") == Some(d)))
                });
                return Some(match found {
                    Some(work) => json_ok(work, vec![("x-ratelimit-cost-usd", "0")]),
                    None => ApiRaw { status: 404, content_type: "application/json", headers: vec![], body: b"{}".to_vec() },
                });
            }
            let total = works.len();
            works.truncate(per_page);
            Some(json_ok(
                json!({
                    "meta": { "count": total },
                    "results": works
                }),
                vec![("x-ratelimit-cost-usd", if query.contains("filter=") { "0.0001" } else { "0.001" })],
            ))
        }
        ("content.openalex.org", "/works/W4390000001.pdf") => Some(ApiRaw {
            status: 200, content_type: "application/pdf", headers: vec![("x-ratelimit-cost-usd", "0.01")], body: survey_pdf(),
        }),
        ("api.tavily.com", "/crawl" | "/map") => {
            let request: serde_json::Value = serde_json::from_slice(body.unwrap_or_default()).ok()?;
            let mut urls = vec!["https://fixture.example.invalid/stats/bulletin-2024.html", "https://fixture.example.invalid/stats/sample-city-2024.html"];
            urls.truncate(request["limit"].as_u64().unwrap_or(10) as usize);
            let results = if path == "/crawl" {
                json!(urls.iter().map(|url| json!({"url": url, "raw_content": "# 示例市统计简报\n\n示例市城镇调查失业率为 5.1%。\n\n新增就业人数稳步增长。"})).collect::<Vec<_>>())
            } else { json!(urls) };
            Some(json_ok(json!({"results": results, "usage": {"credits": if path == "/crawl" { 2 } else { 1 }}, "request_id": "mock-tavily"}), vec![]))
        }
        _ => None,
    }
}

fn ok(content_type: &'static str, body: impl Into<Vec<u8>>) -> Raw {
    Raw { status: 200, content_type, body: body.into() }
}

fn not_found() -> Raw {
    Raw { status: 404, content_type: "text/html; charset=utf-8", body: "<html><body><h1>404 Not Found</h1></body></html>".into() }
}

/// 某个路径在第 `round` 轮（1 = 第一版，2 = 更新以后）的内容
pub fn page(path: &str, round: u32) -> Raw {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if path.ends_with(SCANNED) {
        return ok("application/pdf", scanned_pdf());
    }
    if path.ends_with(MISSING) {
        return not_found();
    }
    let Some(doc) = fixture::doc_for(path).filter(|d| d.exists_in(round)) else { return not_found() };
    let html = "text/html; charset=utf-8";
    match doc.path {
        "/stats/bulletin-2024.html" if round >= 2 => ok(html, include_str!("../../fixtures/web/bulletin-2024-r2.html")),
        "/stats/bulletin-2024.html" => ok(html, include_str!("../../fixtures/web/bulletin-2024.html")),
        "/stats/labour-table.csv" => ok("text/csv", include_str!("../../fixtures/web/labour-table.csv")),
        "/survey/youth-survey-2024.pdf" => ok("application/pdf", survey_pdf()),
        // 故意给一个不对的类型：要按内容认出是表格
        "/platform/platform-2024q4.xlsx" => ok("application/octet-stream", platform_xlsx()),
        "/news/daily-relay.html" => ok(html, include_str!("../../fixtures/web/daily-relay.html")),
        "/blog/blog-rumor.html" => ok(html, include_str!("../../fixtures/web/blog-rumor.html")),
        "/stats/sample-city-2024.html" => ok(html, include_str!("../../fixtures/web/sample-city-2024.html")),
        "/stats/h1-2025.html" => ok(html, include_str!("../../fixtures/web/h1-2025.html")),
        _ => not_found(),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 一张工作表的 XLSX：字符串用内联写法，能当数的写成数
pub fn xlsx(sheet: &str, rows: &[&[&str]]) -> Vec<u8> {
    let mut data = String::new();
    for (r, row) in rows.iter().enumerate() {
        data.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, cell) in row.iter().enumerate() {
            let at = format!("{}{}", (b'A' + c as u8) as char, r + 1);
            if !cell.is_empty() && cell.parse::<f64>().is_ok() {
                data.push_str(&format!("<c r=\"{at}\"><v>{cell}</v></c>"));
            } else {
                data.push_str(&format!("<c r=\"{at}\" t=\"inlineStr\"><is><t>{}</t></is></c>", xml_escape(cell)));
            }
        }
        data.push_str("</row>");
    }
    let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let mut pkg = Package::new();
    pkg.set(
        "[Content_Types].xml",
        format!("{decl}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>").into_bytes(),
    );
    pkg.set(
        "_rels/.rels",
        format!("{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>").into_bytes(),
    );
    pkg.set(
        "xl/workbook.xml",
        format!("{decl}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>", xml_escape(sheet)).into_bytes(),
    );
    pkg.set(
        "xl/_rels/workbook.xml.rels",
        format!("{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>").into_bytes(),
    );
    pkg.set("xl/worksheets/sheet1.xml", format!("{decl}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{data}</sheetData></worksheet>").into_bytes());
    pkg.write().unwrap_or_default()
}

pub fn platform_xlsx() -> Vec<u8> {
    xlsx("岗位与薪资", &[&["示例招聘平台 2024 年第四季度岗位数据"], &["城市", "季度", "新发布岗位数（个）", "平均招聘月薪（元）"], &["示例市", "2024Q4", "48200", "8520"], &["样本市", "2024Q4", "61500", "9140"]])
}

/// 把若干对象拼成一个 PDF（算好交叉引用表）
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    pdf_with(objects, "")
}

/// `trailer`：文件末尾的字典里多写的
fn pdf_with(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R {trailer}>>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// 带文字的 PDF：一页，每行一段。字体不嵌入，文字靠 ToUnicode 对照表（提取文字够用；阅读器里看不到字形）。
pub fn text_pdf(lines: &[&str]) -> Vec<u8> {
    text_pdf_with(lines, &[])
}

/// 另带文档信息（`("Subject", "…")`）
pub fn text_pdf_with(lines: &[&str], info: &[(&str, &str)]) -> Vec<u8> {
    // 每个不同的字符给一个编号（从 1 起），内容流里写编号，对照表里写它是哪个字
    let mut chars: Vec<char> = Vec::new();
    let mut code = |c: char| -> usize {
        match chars.iter().position(|x| *x == c) {
            Some(i) => i + 1,
            None => {
                chars.push(c);
                chars.len()
            }
        }
    };
    let mut content = String::from("BT\n/F1 12 Tf\n72 770 Td\n18 TL\n");
    // 每个字 12pt 宽：一行最多 36 个字，长的折行（PDFKit 只取页面里的字，伸出页面的会丢）
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        for part in chars.chunks(36) {
            let hex: String = part.iter().map(|c| format!("{:04X}", code(*c))).collect();
            content.push_str(&format!("<{hex}> Tj\nT*\n"));
        }
    }
    content.push_str("ET");
    let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    for block in chars.chunks(100).enumerate().map(|(n, block)| (n * 100, block)) {
        cmap.push_str(&format!("{} beginbfchar\n", block.1.len()));
        for (i, c) in block.1.iter().enumerate() {
            let mut units = [0u16; 2];
            let utf16: String = c.encode_utf16(&mut units).iter().map(|u| format!("{u:04X}")).collect();
            cmap.push_str(&format!("<{:04X}> <{utf16}>\n", block.0 + i + 1));
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
    let hex = |s: &str| s.encode_utf16().map(|u| format!("{u:04X}")).collect::<String>();
    let info: String = info.iter().map(|(k, v)| format!("/{k} <FEFF{}> ", hex(v))).collect();
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 8 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /FixtureSans /Encoding /Identity-H /DescendantFonts [5 0 R] /ToUnicode 7 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /FixtureSans /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 6 0 R /DW 1000 /CIDToGIDMap /Identity >>".to_vec(),
        b"<< /Type /FontDescriptor /FontName /FixtureSans /Flags 4 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>".to_vec(),
        stream("", cmap.as_bytes()),
        stream("", content.as_bytes()),
        format!("<< {info}>>").into_bytes(),
    ];
    if info.is_empty() { pdf(&objects[..objects.len() - 1]) } else { pdf_with(&objects, "/Info 9 0 R ") }
}

pub fn survey_pdf() -> Vec<u8> {
    let text = fixture::doc_for("/survey/youth-survey-2024.pdf").map(|d| d.text).unwrap_or_default();
    text_pdf(&text.lines().collect::<Vec<_>>())
}

/// 「扫描版」PDF：一页，只画了一个灰色的方块，没有任何文字
pub fn scanned_pdf() -> Vec<u8> {
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>".to_vec(),
        stream("", b"0.8 g\n72 200 451 500 re\nf"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::content;
    use research_engine::fold::fold;

    /// 原件取出来的正文，和引擎那边手写的正文是同一批文字
    #[test]
    fn raw_fixtures_match_the_engine_text_fixtures() {
        for doc in fixture::DOCS {
            for round in [1, 2] {
                if !doc.exists_in(round) {
                    assert_eq!(page(doc.path, round).status, 404, "{} 第 {round} 轮应当不存在", doc.path);
                    continue;
                }
                let raw = page(doc.path, round);
                assert_eq!(raw.status, 200);
                let ex = content::extract(&raw.body, Some(raw.content_type), doc.path).unwrap();
                assert_eq!(ex.kind.key(), doc.kind, "{}", doc.path);
                let text = fold(&ex.text.unwrap_or_else(|e| panic!("{}：{e}", doc.path)));
                for line in doc.text_in(round).lines().filter(|l| !l.trim().is_empty()) {
                    assert!(text.contains(&fold(line)), "{}（第 {round} 轮）取出来的正文里没有「{line}」", doc.path);
                }
            }
        }
        assert_eq!(page(MISSING, 1).status, 404);
        assert_eq!(page("/nowhere", 1).status, 404);
        // 隐藏的文字不进正文
        let raw = page("/stats/bulletin-2024.html", 1);
        assert!(!content::extract(&raw.body, Some(raw.content_type), "").unwrap().text.unwrap().contains("乘以二"));
    }
}
