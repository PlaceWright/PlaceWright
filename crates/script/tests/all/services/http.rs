//! `HttpService`.

use placewright_roles::{WebError, WebMethod};

use super::{answered, check, server, world};

#[test]
fn json_goes_there_and_back() {
    check(
        &world(),
        r#"
        assert(http:JSONEncode({1, "two", {three = true}}) == '[1,"two",{"three":true}]')
        assert(http:JSONEncode({}) == "[]")
        local back = http:JSONDecode('{"a": [1, 2.5, null, "x"], "b": {"c": false}}')
        assert(#back.a == 4 or back.a[4] == "x")
        assert(back.a[2] == 2.5 and back.b.c == false)
        assert(http:JSONDecode("5") == 5)
        fails("Can't parse JSON", function() http:JSONDecode("{nope") end)
        fails("Argument 1 missing or nil", function() http:JSONDecode(nil) end)
        local round = {} round.round = round
        fails("tables cannot be cyclic", function() http:JSONEncode(round) end)
        "#,
    );
}

#[test]
fn addresses_are_encoded_and_ids_are_random() {
    check(
        &world(),
        r#"
        assert(http:UrlEncode("https://a.b/c d?e=é&f") == "https%3A%2F%2Fa%2Eb%2Fc%20d%3Fe%3D%C3%A9%26f")
        assert(http:UrlEncode("") == "")
        assert(http:UrlEncode("\0") == "%00")
        local form = "^{%x%x%x%x%x%x%x%x%-%x%x%x%x%-4%x%x%x%-[89ab]%x%x%x%-%x%x%x%x%x%x%x%x%x%x%x%x}$"
        local one, two = http:GenerateGUID(), http:GenerateGUID()
        assert(string.match(one, form), one)
        assert(one == string.lower(one) and one ~= two)
        assert(#http:GenerateGUID(false) == 36)
        "#,
    );
}

#[test]
fn a_request_is_made_and_answered() {
    let (world, web) = server();
    web.will_answer(Ok(answered(201, "Created", b"\xff body")));
    check(
        &world,
        r#"
        local answer = http:RequestAsync({
            Url = "https://api.example.com/things",
            Method = "put",
            Headers = {["X-One"] = "1", ["X-Two"] = 2},
            Body = "hello",
            Compress = Enum.HttpCompression.Gzip,
            Timeout = 2.5,
        })
        assert(answer.Success and answer.StatusCode == 201 and answer.StatusMessage == "Created")
        assert(answer.Headers["content-type"] == "text/plain")
        assert(answer.Body == "\255 body")
        "#,
    );
    let asked = web.last();
    assert_eq!(asked.method, WebMethod::Put);
    assert_eq!(asked.url, "https://api.example.com/things");
    let headers: Vec<_> = asked
        .headers
        .iter()
        .map(|h| (&*h.name, &*h.value))
        .collect();
    assert_eq!(headers, [("X-One", "1"), ("X-Two", "2")]);
    assert_eq!((&asked.body[..], asked.gzip), (&b"hello"[..], true));
    assert_eq!(asked.timeout_ms, 2500);

    // Any status is an answer to it, and only one that never came is an error.
    web.will_answer(Ok(answered(404, "Not Found", b"")));
    web.will_answer(Err(WebError::ConnectFail));
    check(
        &world,
        r#"
        local answer = http:RequestAsync({Url = "http://api.example.com"})
        assert(not answer.Success and answer.StatusCode == 404)
        fails("HttpError: ConnectFail", function()
            http:RequestAsync({Url = "http://api.example.com"})
        end)
        "#,
    );
    assert_eq!(
        (web.last().method, web.last().timeout_ms),
        (WebMethod::Get, 60_000)
    );
}

#[test]
fn get_gives_the_body_and_keeps_it_a_while() {
    let (world, web) = server();
    web.will_answer(Ok(answered(200, "OK", b"first")));
    web.will_answer(Ok(answered(200, "OK", b"second")));
    check(
        &world,
        r#"
        assert(http:GetAsync("https://a.example/x") == "first")
        assert(http:GetAsync("https://a.example/x") == "first")
        assert(http:GetAsync("https://a.example/x", true) == "second")
        "#,
    );
    assert_eq!(web.count(), 2);
    // Another address, other headers and a minute gone are asked anew.
    check(
        &world,
        r#"
        http:GetAsync("https://a.example/y")
        http:GetAsync("https://a.example/x", false, {a = "b"})
        "#,
    );
    world.steps(60 * 60);
    assert_eq!(web.count(), 4);
    let mut told = answered(200, "OK", b"never");
    told.headers = vec![("cache-control".to_owned(), "private, no-store".to_owned())];
    web.will_answer(Ok(told));
    check(
        &world,
        r#"
        assert(http:GetAsync("https://a.example/x") == "never")
        assert(http:GetAsync("https://a.example/x") == "fine")
        "#,
    );
    web.will_answer(Ok(answered(500, "Internal Server Error", b"")));
    check(
        &world,
        r#"
        fails("HTTP 500 (Internal Server Error)", function()
            http:GetAsync("https://a.example/bad")
        end)
        "#,
    );
}

#[test]
fn post_says_what_its_body_is() {
    let (world, web) = server();
    let kind = |source: &str| {
        check(&world, source);
        let asked = web.last();
        assert_eq!(asked.method, WebMethod::Post);
        let is_kind =
            |h: &&placewright_roles::WebHeader| h.name.eq_ignore_ascii_case("content-type");
        let kinds: Vec<_> = asked.headers.iter().filter(is_kind).collect();
        assert_eq!(kinds.len(), 1);
        (kinds[0].value.clone(), asked.gzip)
    };
    let json = r#"assert(http:PostAsync("https://a.example", "{}") == "fine")"#;
    assert_eq!(kind(json), ("application/json".to_owned(), false));
    let form = r#"http:PostAsync("https://a.example", "a=b",
        Enum.HttpContentType.ApplicationUrlEncoded, true)"#;
    let expected = "application/x-www-form-urlencoded".to_owned();
    assert_eq!(kind(form), (expected, true));
    let own = r#"http:PostAsync("https://a.example", "a", Enum.HttpContentType.TextPlain, false,
        {["content-type"] = "text/csv"})"#;
    assert_eq!(kind(own), ("text/csv".to_owned(), false));
}

#[test]
fn a_request_that_breaks_a_rule_is_refused() {
    let (world, web) = server();
    check(
        &world,
        r#"
        local function ask(options)
            return function() http:RequestAsync(options) end
        end
        fails("Argument 1 missing or nil", ask(nil))
        fails("Invalid request options", ask(5))
        fails("Unrecognized request option Foo", ask({Url = "http://a.example", Foo = 1}))
        fails("Empty URL", ask({Url = ""}))
        fails("URL must be http", ask({Url = "ftp://a.example"}))
        fails("URL must be http", ask({Url = "a.example"}))
        fails("is not a method", ask({Url = "http://a.example", Method = "BREW"}))
        fails("Body should be a string", ask({Url = "http://a.example", Method = "POST", Body = {}}))
        fails("Body should be empty for 'GET' or 'HEAD' method",
            ask({Url = "http://a.example", Body = "x"}))
        fails("Timeout should be", ask({Url = "http://a.example", Timeout = 0}))
        fails("Timeout should be", ask({Url = "http://a.example", Timeout = 61}))
        for _, name in {"User-Agent", "content-length", "Roblox-Id"} do
            fails("is not allowed!", ask({Url = "http://a.example", Headers = {[name] = "1"}}))
        end
        fails("cannot be sent", ask({Url = "http://a.example", Headers = {a = "b\r\nc: d"}}))
        fails("cannot be sent", ask({Url = "http://a.example", Headers = {["a b"] = "c"}}))
        fails("should be a string", ask({Url = "http://a.example", Headers = {a = {}}}))
        fails("only available in Studio", function()
            http:CreateWebStreamClient(Enum.WebStreamClientType.SSE, {Url = "http://a.example"})
        end)
        fails("Argument 2 missing or nil", function() http:PostAsync("http://a.example") end)
        "#,
    );
    assert_eq!(web.count(), 0);
}

#[test]
fn a_minute_has_five_hundred_requests() {
    let (world, web) = server();
    check(
        &world,
        r#"
        for _ = 1, 500 do
            task.spawn(http.GetAsync, http, "https://a.example", true)
        end
        fails("Number of requests exceeded limit", function()
            http:GetAsync("https://a.example", true)
        end)
        task.wait(0.5)
        http:GetAsync("https://a.example", true)
        "#,
    );
    assert_eq!(web.count(), 501);
}

#[test]
fn a_secret_is_sent_where_it_may_go_and_never_read() {
    let (world, web) = server();
    check(
        &world,
        r#"
        local key = http:GetSecret("key")
        assert(typeof(key) == "Secret" and tostring(key) == "Secret(key)", tostring(key))
        local bearer = key:AddPrefix("Bearer "):AddSuffix("!")
        assert(tostring(bearer) == "Bearer Secret(key)!", tostring(bearer))
        assert(tostring(key:addPrefix("a"):addSuffix("b")) == "aSecret(key)b")
        fails("is not a valid member of Secret", function() return key.Value end)
        fails("Can't find secret with given key", function() http:GetSecret("none") end)
        fails("", function() return key .. "" end)
        assert(http:JSONEncode({key = key}) == '{"key":null}', http:JSONEncode({key = key}))
        fails("", function() workspace:SetAttribute("Key", key) end)
        http:RequestAsync({
            Url = "https://api.example.com/x",
            Headers = {Authorization = bearer, Other = "1"},
        })
        for _, url in {
            "https://evil.net/", "https://api.example.com.evil.net/",
            "https://api.example.com@evil.net/", "https://evil.net/?api.example.com",
        } do
            fails("only be sent to the domain", function()
                http:GetAsync(url, true, {Authorization = key})
            end)
        end
        fails("Body should be a string", function()
            http:RequestAsync({Url = "https://api.example.com", Method = "POST", Body = key})
        end)
        "#,
    );
    assert_eq!(web.count(), 1);
    let headers: Vec<_> = web.last().headers;
    assert_eq!(
        (&*headers[0].value, headers[0].secret),
        ("Bearer abc!", true)
    );
    assert_eq!((&*headers[1].value, headers[1].secret), ("1", false));
    // An address may be one, and its answer is never given again.
    check(
        &world,
        r#"
        local address = http:GetSecret("address"):AddSuffix("?a=b")
        http:GetAsync(address)
        http:GetAsync(address)
        fails("only be sent to the domain", function()
            http:GetAsync(http:GetSecret("address"):AddPrefix("https://evil.net/?"))
        end)
        "#,
    );
    assert_eq!(web.count(), 3);
    assert_eq!(web.last().url, "https://hook.example.com/s3cret?a=b");
}

#[test]
fn only_a_server_whose_place_says_so_makes_requests() {
    let ask = |words: &str| {
        format!(
            r#"
            fails("{words}", function() http:GetAsync("https://a.example") end)
            fails("{words}", function() http:PostAsync("https://a.example", "") end)
            fails("{words}", function() http:RequestAsync({{Url = "https://a.example"}}) end)
            "#
        )
    };
    let (client, web) = server();
    client.runtime.follow_server();
    check(
        &client,
        &ask("Http requests can only be executed by game server"),
    );
    let (off, _) = server();
    let service = off.service("HttpService");
    let no = placewright_core::Value::Bool(false);
    let _ = off
        .model
        .borrow_mut()
        .set_unchecked(service, "HttpEnabled", no);
    check(&off, "assert(http.HttpEnabled == false)");
    check(&off, &ask("Http requests are not enabled"));
    check(&off, "fails('', function() http.HttpEnabled = true end)");
    assert_eq!(web.count(), 0);
}
