//! Photos on X.
//!
//! The engine reads an X post's videos and skips its photos, so a post of
//! photos has, to it, nothing in it at all. The post is read here instead from
//! the endpoint X's embedded-post widget uses, which serves any public post to
//! a signed-out visitor. Videos and GIFs stay the engine's, which reads them
//! better than this endpoint describes them; in a post that has both, the
//! photos read here are put in order around the videos the engine reads.

use reqwest::header::{ACCEPT, AUTHORIZATION, COOKIE};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::model::{MediaMetadata, PlatformId};
use crate::providers::{detect, image_format};
use crate::settings::Settings;

use super::{title_from_text, MixedPost, Post, Reading};

const ENDPOINT: &str = "https://cdn.syndication.twimg.com/tweet-result";
const CONVERSATION_API: &str = "https://x.com/i/api/2/timeline/conversation";
const GRAPHQL_TWEET: &str =
    "https://x.com/i/api/graphql/zAz9764BcLZOJ0JU2wrd1A/TweetResultByRestId";
// X's public web-client bearer token, paired with the user's own session cookies + ct0.
const WEB_BEARER: &str = "Bearer AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA";
const GRAPHQL_FEATURES: &str = r#"{"creator_subscriptions_tweet_preview_api_enabled":true,"communities_web_enable_tweet_community_results_fetch":true,"c9s_tweet_anatomy_moderator_badge_enabled":true,"articles_preview_enabled":true,"responsive_web_edit_tweet_api_enabled":true,"graphql_is_translatable_rweb_tweet_is_translatable_enabled":true,"view_counts_everywhere_api_enabled":true,"longform_notetweets_consumption_enabled":true,"responsive_web_twitter_article_tweet_consumption_enabled":true,"tweet_awards_web_tipping_enabled":false,"freedom_of_speech_not_reach_fetch_enabled":true,"standardized_nudges_misinfo":true,"tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled":true,"longform_notetweets_rich_text_read_enabled":true,"longform_notetweets_inline_media_enabled":true,"responsive_web_enhance_cards_enabled":false}"#;

/// The engine's title length for X posts, so photo and video titles read alike.
const TITLE_CHARS: usize = 72;

pub async fn analyze(url: &str, settings: &Settings) -> AppResult<Reading> {
    let Some(address) = status_address(url) else {
        return Ok(Reading::Elsewhere);
    };
    let Some(token) = syndication_token(&address.id) else {
        return Ok(Reading::Elsewhere);
    };

    let client = crate::net::client(settings)?;
    let response = client
        .get(format!("{ENDPOINT}?id={}&token={token}&lang=en", address.id))
        .header(ACCEPT, "application/json")
        .send()
        .await?;

    let status = response.status();
    let syndication = if status.as_u16() == 404 {
        Ok((Reading::Elsewhere, true))
    } else if !status.is_success() {
        Err(AppError::from_status(
            status.as_u16(),
            "the post could not be read",
        ))
    } else {
        let body = response.text().await?;
        let post: Value = serde_json::from_str(&body)
            .map_err(|err| AppError::Parse(format!("the post data was unreadable: {err}")))?;
        let reading = parse_post(&post, url, address.photo);
        let retry_signed_in =
            matches!(reading, Reading::Hidden) || post.get("id_str").is_none();
        Ok((reading, retry_signed_in))
    };

    let should_try_auth = match &syndication {
        Ok((_, retry)) => *retry,
        Err(_) => true,
    };
    if should_try_auth {
        if let Some(reading) = fetch_authenticated(&client, &address, url, settings).await {
            return Ok(reading);
        }
    }

    syndication.map(|(reading, _)| reading)
}

fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key.trim() == name && !value.trim().is_empty()).then_some(value.trim())
    })
}

async fn fetch_authenticated(
    client: &reqwest::Client,
    address: &StatusAddress,
    requested_url: &str,
    settings: &Settings,
) -> Option<Reading> {
    let cookies =
        crate::bridge::site_cookie_header(settings, crate::bridge::Site::X, "https://x.com/")?;
    let csrf = cookie_value(&cookies, "ct0")?;

    let authed = |req: reqwest::RequestBuilder| {
        req.header(ACCEPT, "application/json")
            .header(AUTHORIZATION, WEB_BEARER)
            .header(COOKIE, &cookies)
            .header("x-csrf-token", csrf)
            .header("x-twitter-auth-type", "OAuth2Session")
            .header("x-twitter-active-user", "yes")
    };

    let conv_req = authed(client.get(format!("{CONVERSATION_API}/{}.json", address.id))).query(&[
        ("tweet_mode", "extended"),
        ("include_entities", "true"),
        ("include_ext_media_color", "true"),
        ("include_ext_sensitive_media_warning", "true"),
        ("simple_quoted_tweet", "true"),
        ("count", "20"),
    ]);
    if let Some(json) = send_json(conv_req).await {
        if let Some(reading) =
            parse_conversation_post(&json, &address.id, requested_url, address.photo)
        {
            return Some(reading);
        }
    }

    let variables = serde_json::json!({
        "tweetId": address.id,
        "withCommunity": false,
        "includePromotedContent": false,
        "withVoice": false,
    })
    .to_string();
    let gql_req = authed(client.get(GRAPHQL_TWEET)).query(&[
        ("variables", variables.as_str()),
        ("features", GRAPHQL_FEATURES),
    ]);
    let json = send_json(gql_req).await?;
    parse_graphql_post(&json, requested_url, address.photo)
}

async fn send_json(request: reqwest::RequestBuilder) -> Option<Value> {
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = response.text().await.ok()?;
    serde_json::from_str(&body).ok()
}

struct StatusAddress {
    id: String,
    /// 1-based, when the address points at one photo of the post.
    photo: Option<usize>,
}

/// The post an X or Twitter address points at.
fn status_address(url: &str) -> Option<StatusAddress> {
    let (id, rest) = post_path(url)?;

    let photo = match (rest.first().map(String::as_str), rest.get(1)) {
        (Some("photo"), Some(number)) => number.parse::<usize>().ok().filter(|n| *n >= 1),
        // A video number is the engine's to follow.
        (Some("video"), _) => return None,
        _ => None,
    };

    Some(StatusAddress { id, photo })
}

/// Whether `url` is an X post, a link to one of its photos or videos included.
pub fn is_post(url: &str) -> bool {
    post_path(url).is_some()
}

/// The id in an X or Twitter post's address, and the segments after it.
fn post_path(url: &str) -> Option<(String, Vec<String>)> {
    let info = detect::classify(url)?;
    let host = info.host.trim_start_matches("www.").trim_start_matches("mobile.");
    if host != "x.com" && host != "twitter.com" {
        return None;
    }

    let path = info.path.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').filter(|segment| !segment.is_empty()).collect();
    let marker = segments
        .iter()
        .position(|segment| *segment == "status" || *segment == "statuses")?;
    let id = *segments.get(marker + 1)?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    let rest = segments[marker + 2..].iter().map(|segment| segment.to_string()).collect();
    Some((id.to_string(), rest))
}

struct TweetFields<'a> {
    id: &'a str,
    text: &'a str,
    name: Option<&'a str>,
    handle: Option<&'a str>,
    created_at: Option<&'a str>,
    like_count: Option<u64>,
    media: Vec<&'a Value>,
}

fn parse_created_at(raw: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .or_else(|_| chrono::DateTime::parse_from_str(raw, "%a %b %d %H:%M:%S %z %Y"))
        .ok()
        .map(|time| time.format("%Y%m%d").to_string())
}

fn build_reading(fields: TweetFields<'_>, requested_url: &str, photo: Option<usize>) -> Reading {
    let is_photo = |item: &Value| item.get("type").and_then(Value::as_str) == Some("photo");
    if !fields.media.iter().any(|item| is_photo(item)) {
        return Reading::Elsewhere;
    }

    let text = strip_trailing_links(fields.text);
    // The account is the creator, shown beside the title and put in front of
    // it in file names; repeating it in the title would name it twice.
    let title = title_from_text(&text, TITLE_CHARS)
        .or_else(|| fields.name.or(fields.handle).map(|name| format!("Photo by {name}")))
        .unwrap_or_else(|| format!("X post {}", fields.id));

    let status_url = match fields.handle {
        Some(handle) => format!("https://x.com/{handle}/status/{}", fields.id),
        None => format!("https://x.com/i/status/{}", fields.id),
    };

    // An address naming one photo downloads that photo, and stays pointed at
    // it. X numbers a post's media together, photos and videos alike.
    let chosen = photo.filter(|number| fields.media.get(number - 1).is_some_and(|item| is_photo(item)));
    let canonical_url = match chosen {
        Some(number) => format!("{status_url}/photo/{number}"),
        None => status_url,
    };

    let post_info = Post {
        platform: PlatformId::Twitter,
        url: requested_url.to_string(),
        canonical_url,
        title,
        creator: fields.name.or(fields.handle).map(str::to_string),
        description: (!text.is_empty()).then_some(text),
        upload_date: fields.created_at.and_then(parse_created_at),
        view_count: None,
        like_count: fields.like_count,
    };

    if let Some(number) = chosen {
        return post_info
            .assemble(photo_item(&post_info, number - 1, fields.media[number - 1]).into_iter().collect())
            .map_or(Reading::Elsewhere, Reading::photos);
    }

    if fields.media.iter().all(|item| is_photo(item)) {
        let items = fields
            .media
            .iter()
            .enumerate()
            .filter_map(|(index, item)| photo_item(&post_info, index, item))
            .collect();
        return post_info.assemble(items).map_or(Reading::Elsewhere, Reading::photos);
    }

    // Photos and videos: the photos are kept, and the engine's videos will
    // fill the places in between.
    let mut slots = Vec::with_capacity(fields.media.len());
    for (index, item) in fields.media.iter().enumerate() {
        if is_photo(item) {
            match photo_item(&post_info, index, item) {
                Some(photo) => slots.push(Some(photo)),
                None => return Reading::Elsewhere,
            }
        } else {
            slots.push(None);
        }
    }
    Reading::WithVideos(MixedPost {
        title: post_info.title,
        canonical_url: post_info.canonical_url,
        slots,
    })
}

/// What the post's photos make of it.
fn parse_post(post: &Value, requested_url: &str, photo: Option<usize>) -> Reading {
    // What the widget is given, rather than a 404, for a post X shows only to
    // a signed-in viewer: one marked sensitive is answered this way.
    if post.get("__typename").and_then(Value::as_str) == Some("TweetTombstone") {
        return Reading::Hidden;
    }
    let Some(id) = post.get("id_str").and_then(Value::as_str) else {
        return Reading::Elsewhere;
    };

    // The post's own media first, then that of a post it quotes -- the same
    // order the engine lists the videos in.
    let media: Vec<&Value> = [Some(post), post.get("quoted_tweet")]
        .into_iter()
        .flatten()
        .filter_map(|tweet| tweet.get("mediaDetails").and_then(Value::as_array))
        .flatten()
        .collect();
    let user = post.get("user");
    build_reading(
        TweetFields {
            id,
            text: post.get("text").and_then(Value::as_str).unwrap_or_default(),
            name: user.and_then(|user| user.get("name")).and_then(Value::as_str),
            handle: user.and_then(|user| user.get("screen_name")).and_then(Value::as_str),
            created_at: post.get("created_at").and_then(Value::as_str),
            like_count: post.get("favorite_count").and_then(Value::as_u64),
            media,
        },
        requested_url,
        photo,
    )
}

fn parse_conversation_post(
    body: &Value,
    id: &str,
    requested_url: &str,
    photo: Option<usize>,
) -> Option<Reading> {
    let tweets = body.pointer("/globalObjects/tweets")?;
    let tweet = tweets.get(id)?;
    let quoted = tweet
        .get("quoted_status_id_str")
        .and_then(Value::as_str)
        .and_then(|qid| tweets.get(qid));
    let media: Vec<&Value> = [Some(tweet), quoted]
        .into_iter()
        .flatten()
        .filter_map(|node| {
            node.pointer("/extended_entities/media")
                .or_else(|| node.pointer("/entities/media"))
                .and_then(Value::as_array)
        })
        .flatten()
        .collect();
    let user = tweet
        .get("user_id_str")
        .and_then(Value::as_str)
        .and_then(|uid| body.pointer(&format!("/globalObjects/users/{uid}")));
    Some(build_reading(
        TweetFields {
            id: tweet.get("id_str").and_then(Value::as_str).unwrap_or(id),
            text: tweet
                .get("full_text")
                .or_else(|| tweet.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default(),
            name: user.and_then(|u| u.get("name")).and_then(Value::as_str),
            handle: user.and_then(|u| u.get("screen_name")).and_then(Value::as_str),
            created_at: tweet.get("created_at").and_then(Value::as_str),
            like_count: tweet.get("favorite_count").and_then(Value::as_u64),
            media,
        },
        requested_url,
        photo,
    ))
}

fn unwrap_graphql_tweet(node: &Value) -> Option<&Value> {
    if node.get("__typename").and_then(Value::as_str) == Some("TweetWithVisibilityResults") {
        node.get("tweet")
    } else if node.get("legacy").is_some() {
        Some(node)
    } else {
        None
    }
}

fn parse_graphql_post(body: &Value, requested_url: &str, photo: Option<usize>) -> Option<Reading> {
    let tweet = unwrap_graphql_tweet(body.pointer("/data/tweetResult/result")?)?;
    let legacy = tweet.get("legacy")?;
    let id = tweet
        .get("rest_id")
        .or_else(|| legacy.get("id_str"))
        .and_then(Value::as_str)?;
    let quoted_legacy = tweet
        .pointer("/quoted_status_result/result")
        .and_then(unwrap_graphql_tweet)
        .and_then(|node| node.get("legacy"));
    let media: Vec<&Value> = [Some(legacy), quoted_legacy]
        .into_iter()
        .flatten()
        .filter_map(|node| {
            node.pointer("/extended_entities/media")
                .or_else(|| node.pointer("/entities/media"))
                .and_then(Value::as_array)
        })
        .flatten()
        .collect();
    let user_result = tweet.pointer("/core/user_results/result");
    let user_field = |key: &str| {
        user_result
            .and_then(|u| u.pointer(&format!("/core/{key}")).or_else(|| u.pointer(&format!("/legacy/{key}"))))
            .and_then(Value::as_str)
    };
    Some(build_reading(
        TweetFields {
            id,
            text: legacy
                .get("full_text")
                .or_else(|| legacy.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default(),
            name: user_field("name"),
            handle: user_field("screen_name"),
            created_at: legacy.get("created_at").and_then(Value::as_str),
            like_count: legacy.get("favorite_count").and_then(Value::as_u64),
            media,
        },
        requested_url,
        photo,
    ))
}

/// One photo of a post, at its original size.
fn photo_item(post: &Post, index: usize, item: &Value) -> Option<MediaMetadata> {
    let address = item.get("media_url_https").and_then(Value::as_str)?;
    let (stem, extension) = address.rsplit_once('.')?;
    let dimension = |orig_key: &str, size_key: &str| {
        item.pointer(&format!("/original_info/{orig_key}"))
            .or_else(|| item.pointer(&format!("/sizes/large/{size_key}")))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };

    let mut photo = image_format(
        format!("photo-{}", index + 1),
        format!("{stem}?format={extension}&name=orig"),
        dimension("width", "w"),
        dimension("height", "h"),
        Vec::new(),
    );
    // The address has no extension of its own; the query names it.
    photo.container = if extension.eq_ignore_ascii_case("jpeg") {
        "jpg".to_string()
    } else {
        extension.to_ascii_lowercase()
    };
    Some(post.item(photo, Some(format!("{stem}?format={extension}&name=medium"))))
}

/// Post text ends with the short link to its own media; it is not part of what
/// anyone wrote.
fn strip_trailing_links(text: &str) -> String {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    while words.last().is_some_and(|word| word.starts_with("https://t.co/") || word.starts_with("http://t.co/")) {
        words.pop();
    }
    words.join(" ")
}

/// The token the embed widget sends with a post id: in JavaScript,
/// `((id / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, '')`.
fn syndication_token(id: &str) -> Option<String> {
    let id: f64 = id.parse().ok()?;
    let token = to_radix_string(id / 1e15 * std::f64::consts::PI, 36).replace(['0', '.'], "");
    (!token.is_empty()).then_some(token)
}

/// `Number.prototype.toString(radix)` as JavaScript engines implement it: the
/// fraction is written only to the precision the value actually carries, so
/// the digits match what a browser produces.
fn to_radix_string(value: f64, radix: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let base = f64::from(radix);

    let negative = value < 0.0;
    let value = value.abs();
    let mut integer = value.floor();
    let mut fraction = value - integer;

    // Half the distance to the next representable value: beyond that, further
    // digits describe the rounding, not the number. (`value` is non-negative
    // and finite here, so the next value up is the next bit pattern.)
    let next_up = |x: f64| f64::from_bits(x.to_bits() + 1);
    let mut delta = (0.5 * (next_up(value) - value)).max(next_up(0.0));
    let mut fraction_digits: Vec<u8> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= base;
            delta *= base;
            let digit = fraction as u32;
            fraction_digits.push(DIGITS[digit as usize]);
            fraction -= f64::from(digit);

            // Round half to even, carrying into earlier digits as needed.
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                loop {
                    match fraction_digits.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(last) => {
                            let previous = if last > b'9' { u32::from(last - b'a') + 10 } else { u32::from(last - b'0') };
                            if previous + 1 < radix {
                                fraction_digits.push(DIGITS[(previous + 1) as usize]);
                                break;
                            }
                        }
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }

    // Digits below the precision of a large integer are written as zeros.
    let mut integer_digits: Vec<u8> = Vec::new();
    while integer / base >= 9_007_199_254_740_992.0 {
        integer /= base;
        integer_digits.push(b'0');
    }
    loop {
        let remainder = integer % base;
        integer_digits.push(DIGITS[remainder as usize]);
        integer = (integer - remainder) / base;
        if integer <= 0.0 {
            break;
        }
    }
    integer_digits.reverse();

    let mut out = String::with_capacity(integer_digits.len() + fraction_digits.len() + 2);
    if negative {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&integer_digits).unwrap_or("0"));
    if !fraction_digits.is_empty() {
        out.push('.');
        out.push_str(std::str::from_utf8(&fraction_digits).unwrap_or(""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FormatKind, MediaKind};

    #[test]
    fn base_36_matches_what_a_browser_writes() {
        // Reference values from `Number.prototype.toString(36)` in V8.
        let cases = [
            (0.5, "0.i"),
            (1.0 / 3.0, "0.c"),
            (255.5, "73.i"),
            (12345.6789, "9ix.ofuravwu"),
            (0.1, "0.3lllllllllm"),
            (35.99999999999999, "z.zzzzzzzzz"),
            (1e21, "5v1j4f4ds7c000"),
            (2f64.powi(60), "8rc4kbdvss00"),
        ];
        for (value, expected) in cases {
            assert_eq!(to_radix_string(value, 36), expected, "for {value}");
        }
    }

    #[test]
    fn the_token_matches_the_embed_widgets() {
        let cases = [
            ("440322224407314432", "12fb9qdo78ad"),
            ("1799999999999999999", "4d2v7cbm2xj"),
            ("1234567890123456789", "2zqic77uqyk"),
            ("20", "6dq1a2xwd93"),
        ];
        for (id, expected) in cases {
            assert_eq!(syndication_token(id).as_deref(), Some(expected), "for {id}");
        }
    }

    #[test]
    fn recognises_the_addresses_a_post_is_shared_under() {
        let id = |url: &str| status_address(url).map(|address| (address.id, address.photo));
        assert_eq!(id("https://x.com/TheEllenShow/status/440322224407314432"), Some(("440322224407314432".into(), None)));
        assert_eq!(id("https://twitter.com/a/status/123?s=20"), Some(("123".into(), None)));
        assert_eq!(id("https://mobile.x.com/a/status/123/photo/2"), Some(("123".into(), Some(2))));
        assert_eq!(id("https://x.com/i/web/status/123"), Some(("123".into(), None)));
        assert_eq!(id("https://x.com/a/status/123/video/1"), None);
        assert_eq!(id("https://x.com/a"), None);
        assert_eq!(id("https://x.com/a/status/abc"), None);
        assert_eq!(id("https://notx.com/a/status/123"), None);
    }

    fn post(media: Value) -> Value {
        serde_json::json!({
            "__typename": "Tweet",
            "id_str": "440322224407314432",
            "text": "If only Bradley's arm was longer. Best photo ever. #oscars http://t.co/C9U5NOtGap",
            "created_at": "2014-03-03T03:06:13.000Z",
            "favorite_count": 1863479,
            "user": { "name": "The Ellen Show", "screen_name": "TheEllenShow" },
            "mediaDetails": media,
        })
    }

    fn photo(file: &str) -> Value {
        serde_json::json!({
            "type": "photo",
            "media_url_https": format!("https://pbs.twimg.com/media/{file}.jpg"),
            "original_info": { "width": 1920, "height": 1080 },
        })
    }

    fn video() -> Value {
        serde_json::json!({ "type": "video", "media_url_https": "https://pbs.twimg.com/ext_tw_video_thumb/1/pu/img/x.jpg" })
    }

    fn photos(reading: Reading) -> MediaMetadata {
        match reading {
            Reading::Photos(metadata) => *metadata,
            _ => panic!("expected the post to be read as photos"),
        }
    }

    #[test]
    fn a_photo_post_is_read_at_original_size() {
        let meta = photos(parse_post(
            &post(serde_json::json!([photo("BhxWutnCEAAtEQ6")])),
            "https://x.com/TheEllenShow/status/440322224407314432",
            None,
        ));

        assert_eq!(meta.media_kind, MediaKind::Image);
        assert_eq!(meta.title, "If only Bradley's arm was longer. Best photo ever. #oscars");
        assert_eq!(meta.creator.as_deref(), Some("The Ellen Show"));
        assert_eq!(meta.upload_date.as_deref(), Some("20140303"));
        assert_eq!(meta.canonical_url, "https://x.com/TheEllenShow/status/440322224407314432");

        let format = &meta.formats[0];
        assert_eq!(format.kind, FormatKind::Image);
        assert_eq!(format.url.as_deref(), Some("https://pbs.twimg.com/media/BhxWutnCEAAtEQ6?format=jpg&name=orig"));
        assert_eq!(format.container, "jpg");
        assert_eq!(format.quality_label, "1920x1080");
    }

    #[test]
    fn several_photos_make_a_gallery_and_an_address_can_pick_one() {
        let media = serde_json::json!([photo("A"), photo("B"), photo("C")]);
        let gallery = photos(parse_post(&post(media.clone()), "https://x.com/a/status/1", None));
        assert_eq!(gallery.entry_count, Some(3));
        assert_eq!(gallery.entries[2].formats[0].url.as_deref(), Some("https://pbs.twimg.com/media/C?format=jpg&name=orig"));
        // Drawn in the grid at the size X itself shows a post's photos at.
        assert_eq!(gallery.items.len(), 3);
        assert!(gallery
            .items
            .iter()
            .all(|item| item.thumbnail_url.as_deref().is_some_and(|url| url.ends_with("name=medium"))));

        let second = photos(parse_post(&post(media), "https://x.com/a/status/1/photo/2", Some(2)));
        assert!(second.entries.is_empty());
        assert!(second.items.is_empty());
        assert_eq!(second.formats[0].url.as_deref(), Some("https://pbs.twimg.com/media/B?format=jpg&name=orig"));
        assert_eq!(second.canonical_url, "https://x.com/TheEllenShow/status/440322224407314432/photo/2");
    }

    #[test]
    fn a_post_of_videos_or_of_nothing_is_left_to_the_engine() {
        let elsewhere = |reading: Reading| matches!(reading, Reading::Elsewhere);
        assert!(elsewhere(parse_post(&post(serde_json::json!([video()])), "https://x.com/a/status/1", None)));
        assert!(elsewhere(parse_post(&post(serde_json::json!([])), "https://x.com/a/status/1", None)));
    }

    #[test]
    fn a_post_shown_only_to_signed_in_viewers_is_marked_hidden() {
        // The whole of what the endpoint answered for a post marked sensitive.
        let tombstone = serde_json::json!({ "__typename": "TweetTombstone", "tombstone": {} });
        assert!(matches!(parse_post(&tombstone, "https://x.com/a/status/1", None), Reading::Hidden));
    }

    #[test]
    fn every_link_into_a_post_is_a_post() {
        assert!(is_post("https://x.com/a/status/123"));
        assert!(is_post("https://twitter.com/a/status/123/video/1"));
        assert!(is_post("https://mobile.x.com/a/status/123/photo/2"));
        assert!(is_post("https://x.com/i/web/status/123?s=20"));
        assert!(!is_post("https://x.com/a"));
        assert!(!is_post("https://x.com/home"));
        assert!(!is_post("https://x.com/a/status/abc"));
        assert!(!is_post("https://notx.com/a/status/123"));
    }

    #[test]
    fn a_post_of_photos_and_videos_keeps_the_photos_in_their_places() {
        let media = serde_json::json!([video(), photo("A"), video(), photo("B")]);
        let Reading::WithVideos(mixed) = parse_post(&post(media.clone()), "https://x.com/a/status/1", None) else {
            panic!("expected photos waiting for videos");
        };
        let places: Vec<bool> = mixed.slots.iter().map(Option::is_some).collect();
        assert_eq!(places, [false, true, false, true]);

        // A photo named by its position is just that photo, even in a mixed post;
        // a video's position is not a photo to read.
        let one = photos(parse_post(&post(media.clone()), "https://x.com/a/status/1/photo/4", Some(4)));
        assert_eq!(one.formats[0].url.as_deref(), Some("https://pbs.twimg.com/media/B?format=jpg&name=orig"));
        assert!(matches!(
            parse_post(&post(media), "https://x.com/a/status/1/photo/1", Some(1)),
            Reading::WithVideos(_)
        ));
    }

    #[test]
    fn the_media_link_is_not_part_of_the_text() {
        assert_eq!(strip_trailing_links("Look at this https://t.co/abc"), "Look at this");
        assert_eq!(strip_trailing_links("https://t.co/abc"), "");
        assert_eq!(strip_trailing_links("keep https://t.co/abc in the middle"), "keep https://t.co/abc in the middle");
    }

    #[test]
    fn authenticated_x_responses_read_sensitive_multi_photo_and_mixed_posts() {
        let graphql = serde_json::json!({
            "data": {
                "tweetResult": {
                    "result": {
                        "__typename": "TweetWithVisibilityResults",
                        "tweet": {
                            "rest_id": "999111",
                            "core": { "user_results": { "result": { "legacy": { "name": "Alice", "screen_name": "alice" } } } },
                            "legacy": {
                                "full_text": "Two photos https://t.co/abc",
                                "created_at": "Wed Oct 10 20:19:24 +0000 2018",
                                "favorite_count": 42,
                                "extended_entities": {
                                    "media": [photo("P1"), photo("P2")]
                                }
                            }
                        }
                    }
                }
            }
        });
        let gallery = photos(parse_graphql_post(&graphql, "https://x.com/alice/status/999111", None).unwrap());
        assert_eq!(gallery.media_kind, MediaKind::Gallery);
        assert_eq!(gallery.entry_count, Some(2));
        assert_eq!(gallery.upload_date.as_deref(), Some("20181010"));
        assert_eq!(gallery.entries[0].formats[0].url.as_deref(), Some("https://pbs.twimg.com/media/P1?format=jpg&name=orig"));

        let conv = serde_json::json!({
            "globalObjects": {
                "users": { "7": { "name": "Bob", "screen_name": "bob" } },
                "tweets": {
                    "888": {
                        "id_str": "888",
                        "user_id_str": "7",
                        "full_text": "Mixed post",
                        "created_at": "Wed Oct 10 20:19:24 +0000 2018",
                        "extended_entities": { "media": [video(), photo("M1")] }
                    }
                }
            }
        });
        let Reading::WithVideos(mixed) =
            parse_conversation_post(&conv, "888", "https://x.com/bob/status/888", None).unwrap()
        else {
            panic!("expected mixed post from conversation payload");
        };
        let places: Vec<bool> = mixed.slots.iter().map(Option::is_some).collect();
        assert_eq!(places, [false, true]);
        assert_eq!(cookie_value("auth_token=abc; ct0=xyz123; twid=u%3D1", "ct0"), Some("xyz123"));
    }
}
