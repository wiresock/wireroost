// Checks the built-in page in jsdom against a live server.
// node page-test.js <jsdom-dir> <base-url> <owner-token> <agent-token>
// The server may be a used one: every run works in chats of its own (ui-demo-<run>,
// ui-long-<run>, ui-new-<run>, ui-send-<run>, ui-draft-<run>, ui-del-<run>, ui-ext-<run>,
// ui-unread-<run>, ui-quiet-<run>, ui-gone-<run>, ui-again-<run>, ui-crowd-<run>,
// ui-kept-<run>, ui-late-<run>, ui-none-<run>, ui-stays-<run>, ui-brand-<run>, ui-typed-<run>, ui-typed-again-<run>,
// ui-flaky-<run>, ui-swap-<run>, ui-sess-<run>, ui-big-<run>, ui-unsure-poll-<run>,
// ui-unsure-reopen-<run>, ui-fresh-switch-<run>, ui-fresh-poll-<run>, ui-read-<run>, ui-ask-<run>,
// ui-asks-<run>, ui-find-<run>, ui-finds-<run>, ui-find-big-<run>, ui-find-gone-<run>,
// ui-find-race-<run>, ui-find-again-<run>, ui-tome-<run>, ui-tome-other-<run>,
// ui-logs-<run>, ui-calm-<run>, ui-slow-<run>, ui-well-<run>, ui-dead-<n>-<run>, ui-talk-<run>,
// ui-stream-<run>, ui-side-<run>, ui-more-<run>, ui-allow-<run>, ui-stay-<run>,
// ui-stay-other-<run>, ui-left-<run>, ui-left-new-<run>, ui-lost-<run>, ui-below-<run>,
// ui-scroll-<run>, ui-follow-<run>, ui-jump-near-<run>, ui-jump-far-<run>, ui-many-<run>,
// ui-file-<run>, ui-file-other-<run>), waits in
// ui-wait-<run> as the agent, and takes
// the participants' names and their number from GET /agents. It adds ui/agent-<run>,
// ui/boss-<run>, ui/alpha-<run>, ui/beta-<run>, ui/scoped-<run>, ui/rival-<run>, ui/stay-<run>,
// ui/stay-two-<run> and ui/json-<run> to the participants the server
// manages and removes them again. It leaves ui-demo-<run>, ui-new-<run> and ui-send-<run> behind.
// The page acknowledges what it shows as the owner, so the owner's read positions in these
// chats move; the title checks compare the page with the owner's GET /inbox.
const [jsdomDir, base, ownerToken, agentToken] = process.argv.slice(2);
const { JSDOM } = require(jsdomDir);
const assert = require("assert");
const sleep = ms => new Promise(r => setTimeout(r, ms));
const agent = (path, opts = {}) => fetch(base + path, { ...opts, headers: { ...(opts.headers || {}), Authorization: "Bearer " + agentToken } });

async function until(fn, what, ms = 8000) {
  const end = Date.now() + ms;
  for (;;) {
    try { const v = fn(); if (v) return v; } catch (e) {}
    if (Date.now() > end) throw new Error("timed out waiting for: " + what);
    await sleep(50);
  }
}

(async () => {
  const html = await (await fetch(base + "/")).text();
  const run = Date.now().toString(36);
  const demo = "ui-demo-" + run, long = "ui-long-" + run, fresh = "ui-new-" + run;
  const whoAmI = async token => (await (await fetch(base + "/agents", { headers: { Authorization: "Bearer " + token } })).json()).you;
  const ownerName = await whoAmI(ownerToken), agentName = await whoAmI(agentToken);
  // data: ordinary messages, a long one, a big log and an attempt at markup
  const post = (chat, text, q = "") => agent(`/c/${chat}${q}`, { method: "POST", body: text }).then(r => r.json());
  const first = (await post(demo, "Build 3.8.4.12 is ready.", "?type=request&to=" + encodeURIComponent(ownerName))).id;
  await post(demo, "<img src=x onerror=window.__xss=1><script>window.__xss=1</script> <b>не разметка</b>");
  await post(demo, Array.from({ length: 40 }, (_, i) => "строка лога " + i).join("\n"), "?type=status");
  const big = (await post(demo, "L".repeat(200000), "?type=result&reply_to=" + first)).id;
  for (let i = 0; i < 60; i++) await post(long, "сообщение " + i);
  await agent("/status?state=working", { method: "POST", body: "собираю <драйвер>" });
  const roster = (await (await agent("/agents")).json()).agents;

  // The cookies of a browser, by name; windows opened with the same jar are tabs of one
  // browser. Node's fetch keeps no cookies, so the fetch of the window does it.
  const COOKIE = "wireroost_session";
  const withCookies = async (jar, input, init) => {
    const headers = new Headers(init.headers || {});
    if (jar.size && !headers.has("Cookie")) headers.set("Cookie", [...jar].map(([k, v]) => k + "=" + v).join("; "));
    // What a browser says about a write of its page.
    const method = (init.method || "GET").toUpperCase();
    if (method !== "GET" && method !== "HEAD") headers.set("Origin", base);
    // Node's fetch does not take the signal of the window's own AbortController.
    let signal;
    if (init.signal) {
      const stop = new AbortController();
      if (init.signal.aborted) stop.abort();
      init.signal.addEventListener("abort", () => stop.abort());
      signal = stop.signal;
    }
    const r = await fetch(new URL(input, base + "/"), { ...init, headers, signal });
    for (const line of r.headers.getSetCookie()) {
      const [pair, ...attributes] = line.split(";").map(part => part.trim());
      const at = pair.indexOf("=");
      // Out of reach of document.cookie, which the checks below look at.
      assert.ok(attributes.includes("HttpOnly") && attributes.includes("SameSite=Strict"), line);
      if (attributes.includes("Max-Age=0")) jar.delete(pair.slice(0, at)); else jar.set(pair.slice(0, at), pair.slice(at + 1));
    }
    return r;
  };
  const open = (url, jar = new Map(), hook = null, setup = () => {}) => new JSDOM(html, { url, runScripts: "dangerously", pretendToBeVisual: true,
    beforeParse(window) {
      // window.__fetchHook(url, init) may answer a request of the page itself
      // (a promise) or leave it to the server (undefined). Every request of the page is
      // listed in window.__requests, with whether it had a token and the session cookie.
      // Every answer the page got is in window.__answers. A hook given to open() is there for
      // the first request of the page already.
      window.__requests = [];
      window.__answers = [];
      window.__fetchHook = hook;
      window.__jar = jar;
      window.fetch = (input, init) => {
        window.__requests.push({ url: String(input), method: (init && init.method) || "GET",
          token: new Headers((init && init.headers) || {}).has("Authorization"), cookie: jar.has(COOKIE) });
        const answer = (window.__fetchHook && window.__fetchHook(String(input), init || {}))
          || withCookies(jar, input, init || {});
        return answer.then(r => { window.__answers.push({ url: String(input), status: r.status }); return r; });
      };
      window.Element.prototype.scrollIntoView = function () {};
      // Every browser has these; not every jsdom gives them to the page.
      for (const [name, part] of Object.entries({ TextEncoder, TextDecoder })) if (!window[name]) window[name] = part;
      window.prompt = () => window.__promptAnswer;
      window.alert = msg => { window.__alert = msg; };
      // Every write to localStorage or sessionStorage is recorded.
      window.__stored = [];
      const setItem = window.Storage.prototype.setItem;
      window.Storage.prototype.setItem = function (k, v) { window.__stored.push(k); return setItem.call(this, k, v); };
      // The tab is hidden while window.__hidden is true.
      Object.defineProperty(window.document, "hidden", { configurable: true, get: () => !!window.__hidden });
      Object.defineProperty(window.document, "visibilityState", { configurable: true,
        get: () => window.__hidden ? "hidden" : "visible" });
      // The narrow layout (max-width: 860px) while window.__narrow is true; window.__resize()
      // tells the page that the width changed.
      const media = [];
      window.matchMedia = query => ({ media: query, get matches() { return !!window.__narrow; },
        addEventListener: (type, fn) => media.push(fn), removeEventListener() {} });
      window.__resize = () => media.forEach(fn => fn({ matches: !!window.__narrow }));
      Object.defineProperty(window.navigator, "clipboard", { configurable: true,
        value: { writeText: text => { window.__copied = text; return Promise.resolve(); } } });
      setup(window);
    } });
  const dom = open(base + "/");
  const { window } = dom, d = window.document, $ = id => d.getElementById(id);
  const submit = form => form.dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
  // Nothing of the token or the session where a script could read it: no document.cookie, and
  // in the storage only the two switches of the alerts, "on" or "off". The session, if there is
  // one, is in the jar of the browser, which holds nothing else and no token.
  const PREFS = ["wireroost.alerts.sound", "wireroost.alerts.desktop"];
  const nothingStored = (w, inJar) => {
    assert.deepStrictEqual([w.sessionStorage.length, w.document.cookie], [0, ""]);
    for (const [key, value] of Object.entries(w.localStorage)) assert.ok(PREFS.includes(key) && ["on", "off"].includes(value), key + "=" + value);
    assert.deepStrictEqual(w.__stored.filter(key => !PREFS.includes(key)), []);
    assert.deepStrictEqual([...w.__jar.keys()], inJar ? [COOKIE] : []);
    for (const value of w.__jar.values()) assert.ok(/^[0-9a-f]{64}$/.test(value) && value !== ownerToken && value !== agentToken);
  };
  // The page has no code that could keep it anywhere else: it reads and writes localStorage in
  // one place each, for the two switches.
  for (const word of ["sessionStorage", "indexedDB", "document.cookie"]) assert.ok(!html.includes(word), word);
  assert.deepStrictEqual(html.match(/localStorage.*?\(.*?[+,)]/g), ['localStorage.getItem("wireroost.alerts." +', 'localStorage.setItem("wireroost.alerts." +']);
  // How often the page asked to end the session of the browser. Only an owner's click on
  // "Sign out" does.
  const signOuts = w => w.__requests.filter(r => r.method === "DELETE" && r.url === "/session").length;
  const got = (w, url, status, from = 0) => w.__answers.slice(from).filter(r => r.url === url && r.status === status).length;
  // Two more polls of window w answered with 200.
  const pollsOn = async (w, what) => {
    const from = w.__answers.length;
    await until(() => got(w, "/agents", 200, from) >= 2 && got(w, "/inbox", 200, from) >= 2, what, 12000);
    assert.strictEqual(w.document.getElementById("login").style.display, "none", what);
  };
  // A request a hook lets through: of the page in window w, with the cookies of its browser.
  const realFetch = (url, init, w = window) => withCookies(w.__jar, url, init);
  const pathOf = url => url.split("?")[0];
  const ownerGet = path => fetch(base + path, { headers: { Authorization: "Bearer " + ownerToken } });
  const ownerInbox = async () => (await (await ownerGet("/inbox")).json()).inbox;
  const titleFor = inbox => {
    const total = inbox.reduce((n, u) => n + u.unread, 0);
    return total ? `(${total}) WireRoost` : "WireRoost";
  };
  // Waits until the tab title shows what the owner's inbox on the server holds, with a dot
  // when something addressed to the owner came while the tab was hidden.
  const titleAgrees = async (w = window, dot = false) => {
    const end = Date.now() + 10000;
    for (;;) {
      const want = titleFor(await ownerInbox()).replace("WireRoost", dot ? "● WireRoost" : "WireRoost");
      if (w.document.title === want) return want;
      if (Date.now() > end) throw new Error(`the title is "${w.document.title}", the inbox says "${want}"`);
      await sleep(100);
    }
  };
  const item = name => [...d.querySelectorAll(".chat-item")].find(b => b.querySelector(".name").textContent === name);
  const badge = name => { const b = item(name); return b ? b.querySelector(".badge") : undefined; };
  const acksOf = chat => window.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`))
    .map(r => Number(r.url.split("id=")[1]));
  const inInbox = async chat => (await ownerInbox()).find(u => u.chat === chat);
  const type = (id, value, event = "input") => {
    $(id).value = value;
    $(id).dispatchEvent(new window.Event(event, { bubbles: true }));
  };
  // Holds the poller of window w on GET /agents and resolves once a poll is held and the rest
  // of that poll is over; the function it gives lets the poller go on. While it is held, the
  // page polls nothing.
  const holdPoll = async (w = window) => {
    let release, held = false;
    const released = new Promise(r => { release = r; });
    w.__fetchHook = (url, init) => {
      if ((init.method || "GET") !== "GET" || pathOf(url) !== "/agents") return undefined;
      w.__fetchHook = null; held = true;
      return released.then(() => realFetch(url, init, w));
    };
    await until(() => held, "a poll held", 10000);
    await sleep(300);
    return release;
  };
  // An acknowledgement is listed when it is sent; the server has it a moment later.
  const leftInbox = async chat => {
    const end = Date.now() + 8000;
    while (await inInbox(chat)) {
      if (Date.now() > end) throw new Error("the server still counts " + chat + " as unread");
      await sleep(50);
    }
  };

  // The sign-in form is one a password manager can fill: the token is a current password,
  // with a username field next to it.
  assert.strictEqual(d.title, "WireRoost");
  assert.strictEqual($("token").type, "password");
  assert.strictEqual($("token").getAttribute("autocomplete"), "current-password");
  const user = d.querySelector('#login-form input[autocomplete="username"]');
  assert.ok(user && user.value && user.form === $("login-form"));
  assert.ok(user.readOnly && user.hidden);

  // The icon, and the birds: on the sign-in form, in the header and where no chat is open.
  // They are decoration, inside the page, and hold no id that a copy would repeat.
  const icon = d.querySelector('head link[rel="icon"]');
  assert.deepStrictEqual([icon.getAttribute("href"), icon.type], ["/favicon.svg", "image/svg+xml"]);
  assert.strictEqual((await fetch(base + "/favicon.svg")).headers.get("content-type"), "image/svg+xml; charset=utf-8");
  const birdsIn = (selector, doc = d) => doc.querySelectorAll(selector + " svg.birds").length;
  assert.deepStrictEqual([birdsIn("#login-form"), birdsIn("header"), birdsIn("#feed .empty")], [1, 1, 1]);
  for (const svg of d.querySelectorAll("svg.birds")) {
    assert.deepStrictEqual([svg.getAttribute("aria-hidden"), svg.getAttribute("focusable"), svg.getAttribute("fill")],
      ["true", "false", "currentColor"]);
    assert.ok(svg.hasAttribute("viewBox") && !svg.querySelector("[id], text, image, script, use"));
  }

  // A browser that is not signed in: the page asks once who it is, without a token, and shows
  // the form without an error.
  await until(() => got(window, "/agents", 401), "the check at the start");
  await sleep(200);
  assert.deepStrictEqual(window.__requests, [{ url: "/agents", method: "GET", token: false, cookie: false }]);
  assert.deepStrictEqual([$("login").style.display !== "none", $("login-error").textContent], [true, ""]);

  // sign-in with a wrong token
  $("token").value = "wrong";
  submit($("login-form"));
  await until(() => $("login-error").textContent.includes("does not match"), "sign-in error");
  assert.notStrictEqual($("login").style.display, "none");
  nothingStored(window, false);
  assert.strictEqual(signOuts(window), 0);
  // sign-in as the owner: the token is used once, for the session; from then on the cookie of
  // the browser speaks for the page.
  const beforeSignIn = window.__requests.length;
  $("token").value = ownerToken;
  submit($("login-form"));
  await until(() => $("login").style.display === "none", "sign-in");
  assert.ok($("who").textContent.includes(ownerName) && $("who").textContent.includes("owner"));
  assert.strictEqual($("token").value, "");
  nothingStored(window, true);
  await until(() => window.__requests.slice(beforeSignIn).some(r => r.url === "/inbox"), "the first poll");
  const [signedIn, ...polls] = window.__requests.slice(beforeSignIn);
  assert.deepStrictEqual(signedIn, { url: "/session", method: "POST", token: true, cookie: false });
  assert.ok(polls.length >= 3 && polls.every(r => r.cookie && !r.token), JSON.stringify(polls));
  assert.strictEqual(window.location.hash, "");
  assert.strictEqual($("chat-title").textContent, "Select a chat");

  // lists
  await until(() => d.querySelectorAll(".chat-item").length >= 2, "chat list");
  const names = [...d.querySelectorAll(".chat-item .name")].map(e => e.textContent);
  assert.deepStrictEqual(names.slice(0, 2), [long, demo]);       // by latest activity
  await until(() => d.querySelectorAll(".agent").length === roster.length, "participants");
  const agentsText = $("agent-list").textContent;
  assert.ok(agentsText.includes("working") && agentsText.includes("собираю <драйвер>"));
  if (roster.some(a => !a.state)) assert.ok(agentsText.includes("not set"));
  assert.ok(agentsText.includes("last request"));

  // While a participant waits for messages, the pane shows it as waiting, with the
  // description it reported; once the wait ends, the status it reported again.
  const agentBox = name => [...d.querySelectorAll(".agent")].find(b => b.querySelector(".name").textContent === name);
  const shownState = name => {
    const b = agentBox(name), s = b.querySelector(".state"), desc = b.querySelector(".desc");
    return [s.textContent, s.className, desc ? desc.textContent : null];
  };
  assert.deepStrictEqual(shownState(agentName), ["working", "state working", "собираю <драйвер>"]);
  for (const ending of ["the agent goes away", "the time is out"]) {
    const stop = new AbortController();
    const wait = ending === "the time is out" ? 8 : 60;
    const waiting = agent(`/c/ui-wait-${run}/new?wait=${wait}`, { signal: stop.signal }).then(r => r.status, e => e.name);
    await until(() => shownState(agentName)[0] === "waiting", "the agent waiting: " + ending, 7000);
    assert.deepStrictEqual(shownState(agentName), ["waiting", "state waiting", "собираю <драйвер>"]);
    if (ending === "the agent goes away") stop.abort();
    assert.strictEqual(await waiting, ending === "the time is out" ? 200 : "AbortError");
    await until(() => shownState(agentName)[0] === "working", "the reported status again: " + ending, 7000);
    assert.deepStrictEqual(shownState(agentName), ["working", "state working", "собираю <драйвер>"]);
  }

  // Unread messages, from GET /inbox: a badge for each chat, marked when some of them are
  // addressed to the reader, and their total in the tab title.
  await until(() => badge(demo) && badge(long), "unread badges");
  assert.deepStrictEqual([badge(demo).textContent, badge(demo).classList.contains("to-you")], ["4 · @1", true]);
  assert.deepStrictEqual([badge(long).textContent, badge(long).classList.contains("to-you")], ["60", false]);
  assert.ok(item(demo).classList.contains("unread"));
  assert.match(await titleAgrees(), /^\(\d+\) WireRoost$/);

  // a chat with markup, a long message and a big log
  [...d.querySelectorAll(".chat-item")].find(b => b.textContent.includes(demo)).click();
  await until(() => d.querySelectorAll(".msg").length === 4, "feed " + demo);
  // Opening it puts it into the address and acknowledges it up to the last message shown.
  assert.strictEqual(window.location.hash, "#chat=" + demo);
  await until(() => acksOf(demo).length === 1 && !badge(demo), "the chat read");
  assert.deepStrictEqual(acksOf(demo), [big]);
  await leftInbox(demo);
  await titleAgrees();
  assert.strictEqual(window.__xss, undefined);
  assert.strictEqual($("feed").querySelectorAll("img, script, b").length, 0);
  const msgs = [...d.querySelectorAll(".msg")];
  assert.ok(msgs[1].querySelector("pre").textContent.includes("<b>не разметка</b>"));
  assert.ok(msgs[0].textContent.includes("→ " + ownerName) && msgs[0].querySelector(".kind.request"));
  assert.ok(msgs[2].querySelector("pre").classList.contains("folded"));    // a long log is folded
  msgs[2].querySelector(".tools button").click();
  assert.ok(!msgs[2].querySelector("pre").classList.contains("folded"));
  assert.ok(msgs[3].textContent.includes("in reply to #" + first));
  const load = msgs[3].querySelector(".tools button");
  assert.ok(load.textContent.includes("Show in full") && msgs[3].querySelector("pre").textContent.length <= 2048);
  load.click();
  await until(() => msgs[3].querySelector("pre").textContent.length === 200000, "full text on request");
  assert.ok(!$("composer").hidden && !$("delete-chat").hidden);
  assert.strictEqual(birdsIn("#feed"), 0);

  // sending with a recipient, a type and a reference
  [...msgs[0].querySelectorAll(".tools button")].find(b => b.textContent === "Reply").click();
  assert.ok($("reply-label").textContent.includes("#" + first));
  $("kind").value = "response";
  $("text").value = "Принял, смотрю.";
  submit($("composer"));
  await until(() => d.querySelectorAll(".msg").length === 5, "own message in the feed");
  const mine = [...d.querySelectorAll(".msg")].pop();
  assert.ok(mine.classList.contains("mine") && mine.textContent.includes("in reply to #" + first) && mine.querySelector(".kind.response"));
  assert.strictEqual($("text").value, "");
  const hist = await (await agent(`/c/${demo}?limit=1`)).json();
  assert.deepStrictEqual([hist.messages[0].from, hist.messages[0].to, hist.messages[0].type, hist.messages[0].reply_to, hist.messages[0].text],
    [ownerName, agentName, "response", first, "Принял, смотрю."]);

  // a new message from someone else arrives by polling
  await post(demo, "ещё одно");
  await until(() => d.querySelectorAll(".msg").length === 6, "update through after", 10000);
  await until(() => acksOf(demo).length === 2, "the new message read");

  // Unread counts in other chats; reading a chat clears its badge and lowers the title.
  // A hidden tab acknowledges nothing; once it is seen again, the open chat is read.
  {
    const unreadChat = "ui-unread-" + run, quiet = "ui-quiet-" + run;
    await post(unreadChat, "for the owner", "?to=" + encodeURIComponent(ownerName));
    await post(unreadChat, "for everyone");
    await post(quiet, "nothing for the owner");
    await until(() => badge(unreadChat) && badge(quiet), "the badges of two new chats", 10000);
    assert.deepStrictEqual([badge(unreadChat).textContent, badge(unreadChat).classList.contains("to-you")], ["2 · @1", true]);
    assert.ok(badge(unreadChat).title.includes("1 addressed to you"));
    assert.deepStrictEqual([badge(quiet).textContent, badge(quiet).classList.contains("to-you")], ["1", false]);
    const before = await titleAgrees();
    item(unreadChat).click();
    await until(() => d.querySelectorAll(".msg").length === 2 && !badge(unreadChat), "the chat read");
    const lastShown = Number([...d.querySelectorAll(".msg .head span")].filter(e => /^#\d+$/.test(e.textContent)).pop().textContent.slice(1));
    assert.deepStrictEqual(acksOf(unreadChat), [lastShown]);
    await leftInbox(unreadChat);
    const after = await titleAgrees();
    assert.notStrictEqual(after, before);
    assert.ok(badge(quiet));

    window.__hidden = true;
    const hiddenId = (await post(unreadChat, "while nobody looks", "?to=" + encodeURIComponent(ownerName))).id;
    await until(() => $("feed").textContent.includes("while nobody looks"), "the message in the hidden tab", 10000);
    await until(() => badge(unreadChat) && badge(unreadChat).textContent === "1 · @1", "the badge of the open chat in a hidden tab", 10000);
    await sleep(3500);                                             // one more poll
    assert.deepStrictEqual(acksOf(unreadChat), [lastShown]);
    assert.strictEqual((await inInbox(unreadChat)).unread, 1);
    assert.notStrictEqual(await titleAgrees(window, true), after);
    // The poller is held, so the acknowledgement can come only from the tab becoming
    // visible, not from the next poll.
    let releasePoll = await holdPoll();
    assert.deepStrictEqual(acksOf(unreadChat), [lastShown]);
    window.__hidden = false;
    d.dispatchEvent(new window.Event("visibilitychange"));
    await until(() => acksOf(unreadChat).length === 2 && !badge(unreadChat), "the open chat read once the tab is seen", 2000);
    releasePoll();
    assert.deepStrictEqual(acksOf(unreadChat), [lastShown, hiddenId]);
    await leftInbox(unreadChat);
    assert.strictEqual(await titleAgrees(), after);

    // On a narrow screen one pane is shown at a time: with the chat list or the participants in
    // front, the conversation is not seen and nothing is acknowledged. Coming back to it, by
    // the Conversation tab or by a wider window, acknowledges what arrived.
    const tab = name => d.querySelector(`nav.tabs button[data-tab="${name}"]`);
    window.__narrow = true;
    window.__resize();
    tab("chats").click();
    const listId = (await post(unreadChat, "while the list is shown")).id;
    await until(() => $("feed").textContent.includes("while the list is shown"), "the message behind the list", 10000);
    await until(() => badge(unreadChat) && badge(unreadChat).textContent === "1", "the badge behind the list", 10000);
    await sleep(3500);                                             // one more poll
    assert.deepStrictEqual(acksOf(unreadChat), [lastShown, hiddenId]);
    releasePoll = await holdPoll();
    tab("feed").click();
    await until(() => acksOf(unreadChat).length === 3 && !badge(unreadChat), "the chat read on the Conversation tab", 2000);
    assert.strictEqual(acksOf(unreadChat)[2], listId);
    releasePoll();
    tab("agents").click();
    const wideId = (await post(unreadChat, "while the participants are shown")).id;
    await until(() => $("feed").textContent.includes("while the participants are shown"), "the message behind the participants", 10000);
    await sleep(3500);
    assert.strictEqual(acksOf(unreadChat).length, 3);
    releasePoll = await holdPoll();
    window.__narrow = false;
    window.__resize();
    await until(() => acksOf(unreadChat).length === 4, "the chat read in a wide window", 2000);
    assert.strictEqual(acksOf(unreadChat)[3], wideId);
    releasePoll();
    await leftInbox(unreadChat);
    tab("feed").click();

    // Reading the quiet chat, then the owner's own message: nothing more to acknowledge.
    item(quiet).click();
    await until(() => !badge(quiet) && acksOf(quiet).length === 1, "the quiet chat read");
    $("text").value = "my own words";
    submit($("composer"));
    await until(() => d.querySelectorAll(".msg").length === 2, "the own message in the feed");
    await sleep(300);
    assert.strictEqual(acksOf(quiet).length, 1);
    await titleAgrees();

    // The address follows the open chat, and changing it opens another chat; Back returns.
    assert.strictEqual(window.location.hash, "#chat=" + quiet);
    window.location.hash = "#chat=" + unreadChat;
    await until(() => $("chat-title").textContent === unreadChat && d.querySelectorAll(".msg").length === 5, "the chat from the address");
    window.history.back();
    await until(() => $("chat-title").textContent === quiet && window.location.hash === "#chat=" + quiet, "Back to the previous chat");
    // An address without a chat closes the chat, as it is closed there; the draft stays.
    type("text", "kept while closed");
    window.location.hash = "";
    await until(() => $("chat-title").textContent === "Select a chat" && $("composer").hidden, "the chat closed by the address");
    assert.strictEqual(birdsIn("#feed .empty"), 1);
    assert.strictEqual(window.location.hash, "");
    window.history.back();
    await until(() => $("chat-title").textContent === quiet && d.querySelectorAll(".msg").length === 2, "Back to the chat");
    assert.strictEqual($("text").value, "kept while closed");
    type("text", "");
    // An address that is not a chat name changes nothing and asks the server for nothing.
    const asked = window.__requests.length;
    for (const bad of ["#chat=Upper", "#chat=a%2Fb", "#chat=" + "a".repeat(65), "#chat=", "#chat=x y", "#" + unreadChat]) {
      window.location.hash = bad;
      await sleep(100);
      assert.strictEqual($("chat-title").textContent, quiet, bad);
    }
    assert.ok(!window.__requests.slice(asked).some(r => r.url.startsWith("/c/") && !r.url.startsWith("/c/" + quiet)),
      JSON.stringify(window.__requests.slice(asked)));
    window.location.hash = "#chat=" + quiet;
    await sleep(100);
    // The link to the open chat is copied.
    assert.ok(!$("copy-link").hidden);
    $("copy-link").click();
    await until(() => window.__copied, "the copied link");
    assert.strictEqual(window.__copied, base + "/#chat=" + quiet);
    for (const chat of [unreadChat, quiet]) assert.strictEqual((await fetch(base + "/c/" + chat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    await until(() => $("feed").textContent.includes("The chat was deleted"), "the open chat deleted elsewhere", 10000);
  }

  // A draft belongs to its chat. A send still on its way when another chat is opened clears
  // only the draft it came from, and only if that was not edited since; the other chat's
  // draft and its error line stay as they are.
  const sendChat = "ui-send-" + run, draftChat = "ui-draft-" + run;
  const texts = async chat => {
    const r = await agent(`/c/${chat}?limit=50`);
    return r.status === 200 ? (await r.json()).messages.map(m => m.text) : [];
  };
  const serverHas = async (chat, text) => {
    const end = Date.now() + 8000;
    while (!(await texts(chat)).includes(text)) {
      if (Date.now() > end) throw new Error("timed out waiting for the server to have: " + text);
      await sleep(50);
    }
  };
  const openByName = async name => {
    $("new-chat-name").value = name;
    submit($("new-chat"));
    await until(() => $("chat-title").textContent === name && !$("feed").textContent.includes("Loading"), "chat " + name);
  };
  // The next POST to the chat reaches the server at once, but its answer comes to the page
  // only when the returned function is called.
  const holdAnswer = chat => {
    let release;
    const released = new Promise(r => { release = r; });
    window.__fetchHook = (url, init) => {
      if (init.method !== "POST" || pathOf(url) !== "/c/" + chat) return undefined;
      window.__fetchHook = null;
      return realFetch(url, init).then(r => released.then(() => r));
    };
    return release;
  };
  await openByName(sendChat);
  type("text", "from A");
  let release = holdAnswer(sendChat);
  submit($("composer"));
  await openByName(draftChat);
  assert.strictEqual($("text").value, "");
  type("text", "draft in B");
  type("kind", "request", "change");
  await serverHas(sendChat, "from A");
  release();
  await sleep(300);
  assert.deepStrictEqual([$("text").value, $("kind").value, $("send-error").textContent], ["draft in B", "request", ""]);
  await openByName(sendChat);
  await until(() => $("feed").textContent.includes("from A"), "the sent message in its chat");
  assert.deepStrictEqual([$("text").value, $("kind").value, $("send-error").textContent], ["", "message", ""]);
  // An edit made while the send is on its way is a new draft: it stays.
  type("text", "second");
  release = holdAnswer(sendChat);
  submit($("composer"));
  type("text", "second, edited");
  await serverHas(sendChat, "second");
  release();
  await sleep(300);
  assert.deepStrictEqual([$("text").value, $("send-error").textContent], ["second, edited", ""]);
  await openByName(draftChat);
  assert.deepStrictEqual([$("text").value, $("kind").value], ["draft in B", "request"]);
  await openByName(sendChat);
  assert.strictEqual($("text").value, "second, edited");

  // Once the server has taken a message the send is over: when updating the feed after it
  // fails, the page says so, does not call the message "not sent", and keeps no key for a resend.
  type("text", "third");
  const failFeed = (url, init) => {
    if ((init.method || "GET") !== "GET" || pathOf(url) !== "/c/" + sendChat) return undefined;
    window.__fetchHook = null;
    return Promise.reject(new window.TypeError("Failed to fetch"));
  };
  window.__fetchHook = (url, init) => {
    if (init.method !== "POST" || pathOf(url) !== "/c/" + sendChat) return undefined;
    window.__fetchHook = null;
    // Armed when the answer arrives: the page asks for the feed right after it, before
    // any timer of the regular poller can run.
    return realFetch(url, init).then(r => { window.__fetchHook = failFeed; return r; });
  };
  submit($("composer"));
  await until(() => $("send-error").textContent.startsWith("Sent."), "the note that the feed is behind");
  assert.ok(!$("send-error").textContent.includes("Not sent"), $("send-error").textContent);
  assert.strictEqual($("text").value, "");
  assert.strictEqual(window.__fetchHook, null);
  submit($("composer"));                                           // an empty composer sends nothing
  await until(() => $("feed").textContent.includes("third"), "the poller brings the feed up to date", 10000);
  assert.deepStrictEqual(await texts(sendChat), ["from A", "second", "third"]);
  // The same text typed again is a new message with a new key, not a hidden repeat.
  type("text", "third");
  submit($("composer"));
  await serverHas(sendChat, "third");
  await until(() => $("text").value === "", "the second 'third' was sent");
  assert.deepStrictEqual(await texts(sendChat), ["from A", "second", "third", "third"]);

  // Every change of what is sent gets a new Idempotency-Key: the text, the recipient, the type,
  // the reference, also when made without an input event. A send repeated without a change
  // keeps its key. The sends below fail on the way and never reach the server.
  const keys = [];
  window.__fetchHook = (url, init) => {
    if (init.method !== "POST" || pathOf(url) !== "/c/" + sendChat) return undefined;
    keys.push(init.headers["Idempotency-Key"]);
    return Promise.reject(new window.TypeError("Failed to fetch"));
  };
  const attempt = async () => {
    const before = keys.length;
    submit($("composer"));
    await sleep(100);                                              // the failure has been handled by then
    assert.strictEqual(keys.length, before + 1);
    assert.ok($("send-error").textContent.startsWith("Not sent"), $("send-error").textContent);
    return keys[keys.length - 1];
  };
  type("text", "keyed");
  const k1 = await attempt();
  assert.strictEqual(await attempt(), k1);                         // a retry without a change: the same key
  assert.ok($("send-error").textContent.includes("will not create a duplicate"));
  type("kind", "request", "change");
  const k2 = await attempt();
  type("to", agentName, "change");
  const k3 = await attempt();
  const replyButton = msg => [...msg.querySelectorAll(".tools button")].find(b => b.textContent === "Reply");
  replyButton([...d.querySelectorAll(".msg")].pop()).click();
  assert.ok($("reply-label").textContent.includes("reply to #"));
  const k4 = await attempt();
  $("kind").value = "result";                                      // no change event
  const k5 = await attempt();
  $("reply-clear").click();
  const k6 = await attempt();
  assert.strictEqual(new Set([k1, k2, k3, k4, k5, k6]).size, 6, keys.join(" "));
  window.__fetchHook = null;
  assert.deepStrictEqual(await texts(sendChat), ["from A", "second", "third", "third"]);

  // A recipient who is removed from the server is not replaced by 'everyone': the draft keeps
  // the name, says so, and is not sent until a recipient is chosen. (The removal is played by
  // the page's own copy of GET /agents.)
  let posts = 0;
  window.__fetchHook = (url, init) => {
    if (init.method === "POST" && pathOf(url) === "/c/" + sendChat) { posts++; return undefined; }
    if ((init.method || "GET") !== "GET" || pathOf(url) !== "/agents") return undefined;
    return realFetch(url, init).then(r => r.json()).then(j => {
      j.agents = j.agents.filter(a => a.name !== agentName);
      return new Response(JSON.stringify(j), { status: 200, headers: { "Content-Type": "application/json" } });
    });
  };
  const recipient = () => [...$("to").options].find(o => o.value === agentName);
  await until(() => recipient() && recipient().disabled, "the recipient is shown as removed", 10000);
  assert.strictEqual($("to").value, agentName);
  assert.ok($("send-error").textContent.includes("no longer a participant"), $("send-error").textContent);
  submit($("composer"));
  await sleep(300);
  assert.strictEqual(posts, 0);
  assert.ok($("send-error").textContent.includes("no longer a participant"));
  // Another chat's draft is not touched; coming back shows the removed recipient again.
  await openByName(draftChat);
  assert.deepStrictEqual([$("to").value, $("send-error").textContent], ["", ""]);
  await openByName(sendChat);
  assert.strictEqual($("to").value, agentName);
  assert.ok($("send-error").textContent.includes("no longer a participant"));
  // 'everyone' chosen on purpose is sent to everyone.
  type("to", "", "change");
  assert.strictEqual($("send-error").textContent, "");
  submit($("composer"));
  await until(() => $("text").value === "", "the send to everyone");
  assert.strictEqual(posts, 1);
  const last = (await (await agent(`/c/${sendChat}?limit=1`)).json()).messages[0];
  assert.deepStrictEqual([last.text, last.to, last.type], ["keyed", null, "result"]);
  window.__fetchHook = null;
  await until(() => recipient() && !recipient().disabled, "the recipient is back", 10000);

  // A late failure of an earlier send does not overwrite the error line after a later send went
  // through: send A hangs, the draft is edited and sent as B, then A fails.
  for (const failure of ["network", "http"]) {
    let fail;
    const failed = new Promise(r => { fail = r; });
    window.__fetchHook = (url, init) => {
      if (init.method !== "POST" || pathOf(url) !== "/c/" + sendChat) return undefined;
      window.__fetchHook = null;                                   // B goes to the server
      return failed.then(() => failure === "network"
        ? Promise.reject(new window.TypeError("Failed to fetch"))
        : new Response(JSON.stringify({ error: "the server is busy" }), { status: 503, headers: { "Content-Type": "application/json" } }));
    };
    type("text", "A " + failure);
    submit($("composer"));
    type("text", "B " + failure);
    submit($("composer"));
    await serverHas(sendChat, "B " + failure);
    await until(() => $("text").value === "", "B was sent and its draft cleared");
    fail();
    await sleep(300);
    assert.deepStrictEqual([$("text").value, $("send-error").textContent], ["", ""], failure);
  }
  assert.ok(!(await texts(sendChat)).some(t => t.startsWith("A ")));

  // The page's own copy of GET /agents without a participant: a removal from the server as the
  // page sees it. The server itself is not changed.
  const withoutAgent = (url, init) => realFetch(url, init).then(r => r.json()).then(j => {
    j.agents = j.agents.filter(a => a.name !== agentName);
    return new Response(JSON.stringify(j), { status: 200, headers: { "Content-Type": "application/json" } });
  });
  const isAgents = (url, init) => (init.method || "GET") === "GET" && pathOf(url) === "/agents";
  const isSend = (url, init) => init.method === "POST" && pathOf(url) === "/c/" + sendChat;
  const removed = () => recipient() && recipient().disabled;
  const goneLine = () => $("send-error").textContent.includes("no longer a participant");

  // A recipient removed and added again does not change the draft: it keeps its key. A send that
  // the server saved but whose answer was lost is then repeated with the same key and stays one.
  {
    type("to", agentName, "change");
    type("kind", "message", "change");
    type("text", "kept key");
    const sent = [];
    let roster = "full";
    window.__fetchHook = (url, init) => {
      if (isAgents(url, init) && roster === "without") return withoutAgent(url, init);
      if (!isSend(url, init)) return undefined;
      sent.push(init.headers["Idempotency-Key"]);
      // The first attempt reaches the server, but its answer is lost on the way back.
      return sent.length === 1 ? realFetch(url, init).then(() => Promise.reject(new window.TypeError("Failed to fetch")))
        : undefined;
    };
    submit($("composer"));
    await until(() => $("send-error").textContent.includes("will not create a duplicate"), "the lost answer");
    await serverHas(sendChat, "kept key");
    roster = "without";
    await until(removed, "the recipient is shown as removed", 10000);
    assert.ok(goneLine());
    submit($("composer"));                                         // waits for a recipient
    await sleep(200);
    assert.strictEqual(sent.length, 1);
    roster = "full";
    await until(() => recipient() && !recipient().disabled, "the recipient is back", 10000);
    assert.strictEqual($("send-error").textContent, "");
    submit($("composer"));
    await until(() => $("text").value === "", "the repeat went through");
    assert.deepStrictEqual([sent.length, sent[1]], [2, sent[0]]);
    assert.strictEqual((await texts(sendChat)).filter(t => t === "kept key").length, 1);

    // A send that fails after its recipient was removed does not replace the line that says so.
    let fail;
    const failed = new Promise(r => { fail = r; });
    window.__fetchHook = (url, init) => {
      if (isAgents(url, init) && roster === "without") return withoutAgent(url, init);
      if (!isSend(url, init)) return undefined;
      return failed.then(() => Promise.reject(new window.TypeError("Failed to fetch")));
    };
    type("text", "late while removed");
    submit($("composer"));
    roster = "without";
    await until(() => removed() && goneLine(), "the recipient is removed while the send hangs", 10000);
    fail();
    await sleep(300);
    assert.ok(goneLine(), $("send-error").textContent);
    roster = "full";
    await until(() => recipient() && !recipient().disabled, "the recipient is back", 10000);
    window.__fetchHook = null;
    type("text", "");
  }

  // Reply picks the recipient the same way as the 'To' list: a message from a removed
  // participant marks the recipient as removed, one from a live participant clears that.
  // (The removed participant is played by the page's own copy of the feed.)
  {
    const ghost = "ghost/removed";
    window.__fetchHook = (url, init) => {
      if ((init.method || "GET") !== "GET" || pathOf(url) !== "/c/" + sendChat) return undefined;
      return realFetch(url, init).then(r => !r.ok ? r : r.json().then(j => {
        j.messages.forEach(m => { if (m.text === "an old note") m.from = ghost; });
        return new Response(JSON.stringify(j), { status: 200, headers: { "Content-Type": "application/json" } });
      }));
    };
    await post(sendChat, "an old note");
    const live = (await post(sendChat, "a live note")).id;
    await until(() => $("feed").textContent.includes("a live note"), "the two notes in the feed", 10000);
    const byText = text => [...d.querySelectorAll(".msg")].find(m => m.querySelector("pre").textContent === text);
    replyButton(byText("an old note")).click();
    assert.strictEqual($("to").value, ghost);
    assert.ok([...$("to").options].find(o => o.value === ghost).disabled);
    assert.ok(goneLine());
    type("text", "to the ghost");
    let posts = 0;
    const feedHook = window.__fetchHook;
    window.__fetchHook = (url, init) => { if (isSend(url, init)) posts++; return feedHook(url, init); };
    submit($("composer"));
    await sleep(200);
    assert.strictEqual(posts, 0);                                  // not sent to everyone
    replyButton(byText("a live note")).click();
    assert.deepStrictEqual([$("to").value, $("send-error").textContent], [agentName, ""]);
    assert.ok(![...$("to").options].some(o => o.value === ghost));
    submit($("composer"));
    await until(() => $("text").value === "", "the reply to the live note");
    assert.strictEqual(posts, 1);
    window.__fetchHook = null;
    const last = (await (await agent(`/c/${sendChat}?limit=1`)).json()).messages[0];
    assert.deepStrictEqual([last.text, last.to, last.reply_to], ["to the ghost", agentName, live]);
  }

  // The note that the feed could not be updated after send A belongs to A's draft only: when the
  // draft was edited into B before A's answer came, the note does not appear under B.
  {
    let release;
    const released = new Promise(r => { release = r; });
    const failFeed = (url, init) => {
      if ((init.method || "GET") !== "GET" || pathOf(url) !== "/c/" + sendChat) return undefined;
      window.__fetchHook = null;
      return Promise.reject(new window.TypeError("Failed to fetch"));
    };
    window.__fetchHook = (url, init) => {
      if (!isSend(url, init)) return undefined;
      window.__fetchHook = null;
      return realFetch(url, init).then(r => released.then(() => { window.__fetchHook = failFeed; return r; }));
    };
    type("text", "A with a lost feed");
    submit($("composer"));
    type("text", "B, typed meanwhile");
    await serverHas(sendChat, "A with a lost feed");
    release();
    await until(() => window.__fetchHook === null, "the feed request after A failed");
    await sleep(200);
    assert.deepStrictEqual([$("text").value, $("send-error").textContent], ["B, typed meanwhile", ""]);
    type("text", "");
  }

  // A chat deleted elsewhere loses its draft when the page finds out: a chat created again
  // under the name does not get the old reply.
  {
    const elsewhere = "ui-ext-" + run;
    const owner = (path, method = "GET") => fetch(base + path, { method, headers: { Authorization: "Bearer " + ownerToken } });
    const firstId = (await post(elsewhere, "before the deletion")).id;
    await openByName(elsewhere);
    await until(() => d.querySelectorAll(".msg").length === 1, "the chat " + elsewhere);
    replyButton(d.querySelector(".msg")).click();
    type("text", "a reply to a deleted message");
    assert.ok($("reply-label").textContent.includes("#" + firstId));
    assert.strictEqual((await owner("/c/" + elsewhere, "DELETE")).status, 200);
    await until(() => $("feed").textContent.includes("The chat was deleted"), "the deletion noticed by polling", 10000);
    assert.deepStrictEqual([$("text").value, $("reply-label").textContent, $("reply-chip").style.display], ["", "", "none"]);
    await post(elsewhere, "the chat again");
    await until(() => $("feed").textContent.includes("the chat again"), "the chat created again", 10000);
    assert.deepStrictEqual([$("text").value, $("reply-chip").style.display], ["", "none"]);
    assert.strictEqual((await owner("/c/" + elsewhere, "DELETE")).status, 200);
    await openByName(sendChat);
  }

  // A chat deleted elsewhere while another chat is open: its draft goes when the chat is opened
  // again, whether the chat is gone, created again, or created again with more messages than one
  // page holds. A chat that still has the message the draft saw keeps the draft, and so does a
  // chat that has not been created yet.
  {
    const owner = (path, method = "GET") => fetch(base + path, { method, headers: { Authorization: "Bearer " + ownerToken } });
    const chip = () => [$("text").value, $("reply-chip").style.display];
    // Opens the chat, replies to its first message and leaves a text, then opens another chat.
    const leaveDraft = async (chat, text) => {
      await openByName(chat);
      await until(() => d.querySelectorAll(".msg").length >= 1, "the chat " + chat);
      replyButton(d.querySelector(".msg")).click();
      type("text", text);
      assert.deepStrictEqual(chip(), [text, "inline-flex"]);
      await openByName(sendChat);
    };
    const many = async (chat, n) => { for (let i = 0; i < n; i++) await post(chat, "crowd " + i); };

    const gone = "ui-gone-" + run;
    await post(gone, "soon deleted");
    await leaveDraft(gone, "a reply to a deleted chat");
    assert.strictEqual((await owner("/c/" + gone, "DELETE")).status, 200);
    await openByName(gone);
    assert.ok($("feed").textContent.includes("The chat was deleted"), $("feed").textContent);
    assert.deepStrictEqual(chip(), ["", "none"]);

    const again = "ui-again-" + run;
    await post(again, "the first life");
    await leaveDraft(again, "a reply from the first life");
    assert.strictEqual((await owner("/c/" + again, "DELETE")).status, 200);
    await post(again, "the second life");
    await openByName(again);
    await until(() => $("feed").textContent.includes("the second life"), "the chat created again");
    assert.deepStrictEqual(chip(), ["", "none"]);

    // More messages than one page: the page alone cannot tell, the page asks for the message.
    const crowd = "ui-crowd-" + run, kept = "ui-kept-" + run;
    await post(crowd, "the first life");
    await leaveDraft(crowd, "a reply from the first life");
    assert.strictEqual((await owner("/c/" + crowd, "DELETE")).status, 200);
    await many(crowd, 55);
    await openByName(crowd);
    assert.deepStrictEqual(chip(), ["", "none"]);
    const keptFirst = (await post(kept, "still here")).id;
    await leaveDraft(kept, "a reply that still makes sense");
    await many(kept, 55);
    await openByName(kept);
    assert.deepStrictEqual(chip(), ["a reply that still makes sense", "inline-flex"]);
    assert.ok($("reply-label").textContent.includes("#" + keptFirst));
    type("text", "");
    $("reply-clear").click();

    // A chat that does not exist yet keeps its draft and acknowledges nothing.
    const brand = "ui-brand-" + run;
    await openByName(brand);
    type("text", "the first words");
    await openByName(sendChat);
    await openByName(brand);
    assert.ok($("feed").textContent.includes("has no messages yet"), $("feed").textContent);
    assert.strictEqual($("text").value, "the first words");
    await sleep(300);
    assert.deepStrictEqual(acksOf(brand), []);
    type("text", "");

    // A chat deleted elsewhere while its first page is on its way: what the user types meanwhile
    // stays, without the reference to a message the chat no longer has. Both when the chat is
    // gone and when it was created again.
    for (const reborn of [false, true]) {
      const typed = "ui-typed-" + (reborn ? "again-" : "") + run;
      const old = (await post(typed, "the first life")).id;
      await leaveDraft(typed, "old words");
      assert.strictEqual((await owner("/c/" + typed, "DELETE")).status, 200);
      if (reborn) await post(typed, "the second life");
      let release, caught = false;
      const held = new Promise(r => { release = r; });
      window.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || url !== "/c/" + typed) return undefined;
        window.__fetchHook = null; caught = true;
        return held.then(() => realFetch(url, init));
      };
      $("new-chat-name").value = typed;
      submit($("new-chat"));
      await until(() => caught, "the first page of " + typed + " held");
      assert.deepStrictEqual(chip(), ["old words", "inline-flex"]);
      type("text", "typed while it loads");
      release();
      await until(() => $("feed").textContent.includes(reborn ? "the second life" : "The chat was deleted"), "the chat " + typed);
      await sleep(100);
      assert.deepStrictEqual(chip(), ["typed while it loads", "none"], typed);
      assert.ok($("send-error").textContent.includes("#" + old), $("send-error").textContent);
      type("text", "");
      if (reborn) assert.strictEqual((await owner("/c/" + typed, "DELETE")).status, 200);
    }

    // The first page fails on the way and a later poll brings it: the draft is checked then.
    {
      const flaky = "ui-flaky-" + run;
      await post(flaky, "the first life");
      await leaveDraft(flaky, "a reply from the first life");
      assert.strictEqual((await owner("/c/" + flaky, "DELETE")).status, 200);
      await post(flaky, "the second life");
      window.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || url !== "/c/" + flaky) return undefined;
        window.__fetchHook = null;
        return Promise.reject(new window.TypeError("Failed to fetch"));
      };
      $("new-chat-name").value = flaky;
      submit($("new-chat"));
      await until(() => $("feed").textContent.includes("Could not load"), "the failed first page");
      await until(() => $("feed").textContent.includes("the second life"), "the page brought by a poll", 10000);
      assert.deepStrictEqual(chip(), ["", "none"]);
      assert.strictEqual((await owner("/c/" + flaky, "DELETE")).status, 200);
    }

    // The open chat deleted and created again between two polls: the page sees that its last
    // message is gone, drops the old feed and the draft, and loads the new chat.
    {
      const swap = "ui-swap-" + run;
      await post(swap, "the old one");
      await post(swap, "the old two");
      await openByName(swap);
      await until(() => d.querySelectorAll(".msg").length === 2, "the chat " + swap);
      replyButton(d.querySelector(".msg")).click();
      type("text", "a reply to the old chat");
      const releasePoll = await holdPoll();
      assert.strictEqual((await owner("/c/" + swap, "DELETE")).status, 200);
      await post(swap, "the new chat");
      releasePoll();
      await until(() => $("feed").textContent.includes("the new chat"), "the chat created again", 10000);
      assert.ok(!$("feed").textContent.includes("the old"), $("feed").textContent);
      assert.strictEqual(d.querySelectorAll(".msg").length, 1);
      assert.deepStrictEqual(chip(), ["", "none"]);
      assert.ok($("send-error").textContent.includes("created again"), $("send-error").textContent);
      type("text", "to the new chat");
      submit($("composer"));
      await serverHas(swap, "to the new chat");
      await until(() => d.querySelectorAll(".msg").length === 2, "the message in the new chat");
      assert.strictEqual($("send-error").textContent, "");
      assert.strictEqual((await owner("/c/" + swap, "DELETE")).status, 200);
    }

    // Large messages: when the last message shown and the next one do not fit on one page
    // together, the poll still moves on, past every one of them.
    {
      const bigChat = "ui-big-" + run;
      const huge = tag => tag + " " + "x".repeat(40000);
      await post(bigChat, huge("big-A"));
      await openByName(bigChat);
      await until(() => d.querySelectorAll(".msg").length === 1, "the chat " + bigChat);
      for (const tag of ["big-B", "big-C", "big-D"]) await post(bigChat, huge(tag));
      await post(bigChat, "small after the big ones");
      await until(() => $("feed").textContent.includes("small after the big ones"), "the messages after a large one", 10000);
      assert.strictEqual(d.querySelectorAll(".msg").length, 5);
      for (const tag of ["big-B", "big-C", "big-D"]) assert.ok($("feed").textContent.includes(tag + " "), tag);
      assert.strictEqual((await owner("/c/" + bigChat, "DELETE")).status, 200);
    }

    // The request that checks a draft fails (503): the draft is kept as it is, with the message
    // it remembers, and the check is made again, by a poll or by the next opening of the chat.
    for (const via of ["poll", "reopen"]) {
      const unsure = "ui-unsure-" + via + "-" + run;
      await post(unsure, "the first life");
      await leaveDraft(unsure, "a reply from the first life");
      assert.strictEqual((await owner("/c/" + unsure, "DELETE")).status, 200);
      await many(unsure, 55);
      let failing = true, failed = 0;
      window.__fetchHook = (url, init) => {
        if (!failing || (init.method || "GET") !== "GET" || !url.startsWith(`/c/${unsure}?before=`)) return undefined;
        failed++;
        return Promise.resolve(new Response(JSON.stringify({ error: "try again later" }),
          { status: 503, headers: { "Content-Type": "application/json" } }));
      };
      await openByName(unsure);
      assert.deepStrictEqual(chip(), ["a reply from the first life", "inline-flex"], via);
      await until(() => failed >= 2, "the check made again by a poll", 10000);
      assert.deepStrictEqual(chip(), ["a reply from the first life", "inline-flex"], via);
      if (via === "poll") {
        failing = false;
        await until(() => chip()[1] === "none", "the stale draft dropped by a poll", 10000);
      } else {
        await openByName(sendChat);
        failing = false;
        await openByName(unsure);
      }
      assert.deepStrictEqual(chip(), ["", "none"], via);
      window.__fetchHook = null;
      assert.strictEqual((await owner("/c/" + unsure, "DELETE")).status, 200);
    }

    // A check that stays pending keeps the state it began from. Text typed in the conversation
    // now shown survives a switch to another chat and back; a reply picked in that conversation
    // survives the check made by a poll, while the reply from before goes. Once the check is
    // over, the draft belongs to the conversation shown.
    for (const via of ["switch", "poll"]) {
      const fresh = "ui-fresh-" + via + "-" + run;
      const old = (await post(fresh, "the first life")).id;
      await leaveDraft(fresh, "a reply from the first life");
      assert.strictEqual((await owner("/c/" + fresh, "DELETE")).status, 200);
      await many(fresh, 55);
      let failing = true, failed = 0, passed = 0;
      window.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || !url.startsWith(`/c/${fresh}?before=`)) return undefined;
        if (!failing) { passed++; return undefined; }
        failed++;
        return Promise.resolve(new Response(JSON.stringify({ error: "try again later" }),
          { status: 503, headers: { "Content-Type": "application/json" } }));
      };
      await openByName(fresh);
      assert.ok(failed >= 1);
      assert.deepStrictEqual(chip(), ["a reply from the first life", "inline-flex"], via);
      type("text", "fresh words");
      if (via === "switch") {
        await openByName(sendChat);
        failing = false;
        await openByName(fresh);
        assert.ok(passed >= 1);
        assert.deepStrictEqual(chip(), ["fresh words", "none"]);
        assert.ok($("send-error").textContent.includes("#" + old), $("send-error").textContent);
      } else {
        replyButton([...d.querySelectorAll(".msg")].pop()).click();
        const picked = $("reply-label").textContent;
        assert.ok(picked.startsWith("reply to #") && !picked.endsWith("#" + old), picked);
        failing = false;
        await until(() => passed >= 1, "the check made again by a poll", 10000);
        await sleep(300);
        assert.deepStrictEqual(chip(), ["fresh words", "inline-flex"]);
        assert.strictEqual($("reply-label").textContent, picked);
        assert.ok(!$("send-error").textContent.includes("removed"), $("send-error").textContent);
        await openByName(sendChat);
        await openByName(fresh);
        assert.deepStrictEqual(chip(), ["fresh words", "inline-flex"]);
        assert.strictEqual($("reply-label").textContent, picked);
        $("reply-clear").click();
      }
      window.__fetchHook = null;
      type("text", "");
      assert.strictEqual((await owner("/c/" + fresh, "DELETE")).status, 200);
    }

    // An answer for an earlier opening of the chat is dropped: a late 404 of a poll and a late
    // first page neither wipe the newer draft nor replace the feed.
    const late = "ui-late-" + run;
    await post(late, "here to stay");
    await openByName(late);
    await until(() => d.querySelectorAll(".msg").length === 1, "the chat " + late);
    let release, caught = false;
    const held = new Promise(r => { release = r; });
    const notFound = () => new Response(JSON.stringify({ error: "chat '" + late + "' does not exist" }),
      { status: 404, headers: { "Content-Type": "application/json" } });
    window.__fetchHook = (url, init) => {
      if ((init.method || "GET") !== "GET" || !url.startsWith("/c/" + late + "?after=")) return undefined;
      window.__fetchHook = null; caught = true;
      return held.then(notFound);
    };
    await until(() => caught, "a poll of " + late + " on its way", 10000);
    await openByName(sendChat);
    await openByName(late);
    await until(() => d.querySelectorAll(".msg").length === 1, "the chat opened again");
    type("text", "a newer draft");
    release();
    await sleep(300);
    assert.deepStrictEqual([$("text").value, d.querySelectorAll(".msg").length], ["a newer draft", 1]);
    assert.ok(!$("feed").textContent.includes("was deleted"));
    // The first page of an earlier opening comes after the page of the later one.
    caught = false;
    const held2 = new Promise(r => { release = r; });
    window.__fetchHook = (url, init) => {
      if ((init.method || "GET") !== "GET" || url !== "/c/" + late) return undefined;
      window.__fetchHook = null; caught = true;
      return held2.then(notFound);
    };
    await openByName(sendChat);
    $("new-chat-name").value = late;
    submit($("new-chat"));
    await until(() => caught, "the held first page");
    await openByName(sendChat);
    await openByName(late);
    await until(() => d.querySelectorAll(".msg").length === 1, "the chat opened once more");
    release();
    await sleep(300);
    assert.deepStrictEqual([$("text").value, d.querySelectorAll(".msg").length], ["a newer draft", 1]);
    assert.ok(!$("feed").textContent.includes("no messages yet"));
    type("text", "");
    for (const chat of [again, crowd, kept, late]) assert.strictEqual((await owner("/c/" + chat, "DELETE")).status, 200);
    await openByName(sendChat);
  }

  // Deleting a chat drops its draft: a chat created again under the name starts empty.
  const doomed = "ui-del-" + run;
  const doomedFirst = (await post(doomed, "to be deleted")).id;
  await openByName(doomed);
  await until(() => d.querySelectorAll(".msg").length === 1, "the chat to delete");
  replyButton(d.querySelector(".msg")).click();
  type("text", "a stale draft");
  type("kind", "error", "change");
  assert.ok($("reply-label").textContent.includes("#" + doomedFirst));
  window.__promptAnswer = doomed;
  $("delete-chat").click();
  await until(() => $("feed").textContent.includes("The chat was deleted"), "deletion of " + doomed);
  assert.deepStrictEqual([window.location.hash, $("copy-link").hidden], ["", true]);
  await openByName(doomed);
  assert.deepStrictEqual([$("text").value, $("kind").value, $("reply-label").textContent, $("reply-chip").style.display],
    ["", "message", "", "none"]);

  // a long chat: the end of the feed and loading earlier messages
  [...d.querySelectorAll(".chat-item")].find(b => b.textContent.includes(long)).click();
  await until(() => d.querySelectorAll(".msg").length === 50, "end of the feed " + long);
  assert.ok(d.querySelector(".msg pre").textContent === "сообщение 10");
  $("older").click();
  await until(() => d.querySelectorAll(".msg").length === 60, "earlier messages through before");
  assert.strictEqual(d.querySelector(".msg pre").textContent, "сообщение 0");
  assert.strictEqual($("older"), null);

  // deleting: a wrong name is refused, the right one deletes the chat
  window.__promptAnswer = "не то";
  $("delete-chat").click();
  assert.ok(String(window.__alert).includes("was not deleted"));
  assert.strictEqual((await agent(`/c/${long}?limit=1`)).status, 200);
  window.__promptAnswer = long;
  $("delete-chat").click();
  await until(() => $("feed").textContent.includes("The chat was deleted"), "deletion");
  assert.strictEqual((await agent(`/c/${long}?limit=1`)).status, 404);
  await until(() => ![...d.querySelectorAll(".chat-item .name")].some(e => e.textContent === long), "the chat is gone from the list");

  // a new chat from the field on the left
  $("new-chat-name").value = fresh;
  submit($("new-chat"));
  await until(() => $("feed").textContent.includes("has no messages yet"), "empty chat");
  $("text").value = "первое сообщение";
  submit($("composer"));
  await until(() => d.querySelectorAll(".msg").length === 1, "the first message created the chat");
  assert.strictEqual((await agent("/c/" + fresh)).status, 200);

  // What the page showed is acknowledged for the owner: /new has nothing more in the chat.
  const cur = await (await ownerGet(`/c/${demo}/new`)).json();
  assert.deepStrictEqual(cur.messages, []);
  if ((await ownerInbox()).length === 0) assert.strictEqual(await titleAgrees(), "WireRoost");
  else await titleAgrees();

  // Every request since the sign-in went without the token.
  assert.ok(window.__requests.slice(beforeSignIn + 1).every(r => r.cookie && !r.token));
  // Signing out forgets the open chat in the address and the counts in the title, and ends the
  // session.
  const ownerCookie = window.__jar.get(COOKIE);
  $("logout").click();
  assert.deepStrictEqual([window.location.hash, d.title, $("chat-list").children.length], ["", "WireRoost", 0]);
  await until(() => !window.__jar.size, "the cookie taken away");
  nothingStored(window, false);
  assert.deepStrictEqual(window.__requests.filter(r => r.url === "/session").pop(),
    { url: "/session", method: "DELETE", token: false, cookie: true });
  assert.strictEqual((await fetch(base + "/agents", { headers: { Cookie: COOKIE + "=" + ownerCookie } })).status, 401);
  assert.strictEqual($("login-error").textContent, "");
  // sign-in as an agent: no delete button. A chat named in the address while signed out
  // opens after the sign-in.
  window.location.hash = "#chat=" + demo;
  await sleep(50);
  const beforeAgent = window.__requests.length;
  $("token").value = agentToken;
  submit($("login-form"));
  await until(() => $("login").style.display === "none", "sign-in as an agent");
  assert.strictEqual($("chat-title").textContent, demo);
  // a big log does not fit on a non-empty page and goes to the previous one
  await until(() => d.querySelectorAll(".msg").length === 2 && $("older"), "agent feed");
  $("older").click();
  await until(() => d.querySelectorAll(".msg").length === 6, "the previous page with the log preview");
  assert.ok([...d.querySelectorAll(".msg")][3].textContent.includes("Show in full"));
  assert.ok($("delete-chat").hidden);
  // An agent gets no session: its token stays in the tab and goes with every request.
  assert.strictEqual(window.__requests[beforeAgent].url, "/session");
  assert.ok(window.__requests.slice(beforeAgent).every(r => r.token && !r.cookie));
  nothingStored(window, false);
  $("logout").click();
  await sleep(200);
  nothingStored(window, false);
  assert.strictEqual(signOuts(window), 1, "the owner's sign-out only, not the agent's");
  window.close();

  // The session belongs to the browser, not to the tab.
  {
    const jar = new Map(), shown = w => w.document.getElementById("login").style.display === "none";
    const at = (w, id) => w.document.getElementById(id);
    const enter = (w, tok) => {
      at(w, "token").value = tok;
      at(w, "login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    };
    const one = open(base + "/", jar).window;
    enter(one, ownerToken);
    await until(() => shown(one), "sign-in");
    // The page opened again, on a link to a chat: signed in without a token.
    const two = open(base + "/#chat=" + demo, jar).window;
    await until(() => shown(two), "the second tab signed in by the cookie");
    assert.ok(at(two, "who").textContent.includes(ownerName));
    await until(() => at(two, "chat-title").textContent === demo && at(two, "feed").textContent.includes("ещё одно"), "the linked chat");
    assert.ok(two.__requests.every(r => r.method !== "POST" || r.url.startsWith("/c/")));
    assert.ok(two.__requests.every(r => !r.token));
    nothingStored(two, true);

    // An answer to the check that comes after another sign-in has begun changes nothing.
    let release;
    const held = new Promise(r => { release = r; });
    const late = new JSDOM(html, { url: base + "/", runScripts: "dangerously", beforeParse(w) {
      w.fetch = (url, init = {}) => url === "/agents" && !new Headers(init.headers || {}).has("Authorization")
        ? held.then(() => withCookies(jar, url, init)) : withCookies(new Map(), url, init);
    } }).window;
    enter(late, agentToken);
    await until(() => shown(late), "sign-in as an agent before the check is answered");
    release();
    await sleep(300);
    assert.ok(at(late, "who").textContent.includes(agentName));
    late.close();

    // Signing out in one tab signs out the browser: the other tab sees it at its next poll, and
    // a new tab gets the form. Only the tab of the click asks for it.
    const ended = jar.get(COOKIE);
    at(one, "logout").click();
    await until(() => !shown(two), "the second tab signed out", 10000);
    assert.strictEqual(at(two, "login-error").textContent, "The web session has ended: sign in again.");
    assert.strictEqual(at(two, "chat-title").textContent, "Select a chat");
    assert.strictEqual(two.document.querySelectorAll("#feed .empty svg.birds").length, 1);
    await sleep(300);
    assert.deepStrictEqual([signOuts(one), signOuts(two)], [1, 0]);
    nothingStored(two, false);
    assert.strictEqual((await fetch(base + "/agents", { headers: { Cookie: COOKIE + "=" + ended } })).status, 401);
    const three = open(base + "/", jar).window;
    await until(() => got(three, "/agents", 401), "the check at the start");
    await sleep(200);
    assert.deepStrictEqual([shown(three), at(three, "login-error").textContent, signOuts(three)], [false, "", 0]);
    // The same with a cookie the server does not know (any more): it stays, and does no harm.
    const staleJar = new Map([[COOKIE, ended]]), stale = open(base + "/", staleJar).window;
    await until(() => got(stale, "/agents", 401), "the check with an old cookie");
    await sleep(200);
    assert.deepStrictEqual([shown(stale), at(stale, "login-error").textContent, signOuts(stale)], [false, "", 0]);
    enter(stale, ownerToken);
    await until(() => shown(stale), "sign-in over an old cookie");
    assert.notStrictEqual(staleJar.get(COOKIE), ended);
    at(stale, "logout").click();
    await until(() => !staleJar.size, "the cookie taken away");
    stale.close();

    // A sign-in right after a sign-out waits for its answer, which would take the new cookie
    // away.
    enter(three, ownerToken);
    await until(() => shown(three), "sign-in");
    const first = jar.get(COOKIE);
    let letGo, waiting = false;
    const slow = new Promise(r => { letGo = r; });
    three.__fetchHook = (url, init) => {
      if (init.method !== "DELETE" || url !== "/session") return undefined;
      three.__fetchHook = null; waiting = true;
      return slow.then(() => realFetch(url, init, three));
    };
    at(three, "logout").click();
    enter(three, ownerToken);
    await until(() => waiting, "the sign-out on its way");
    await sleep(200);
    assert.ok(!shown(three));
    letGo();
    await until(() => shown(three), "sign-in after the sign-out");
    assert.ok(jar.get(COOKIE) && jar.get(COOKIE) !== first);

    // A sign-out the server did not get is not passed over in silence.
    three.__fetchHook = (url, init) => init.method === "DELETE" ? Promise.reject(new three.TypeError("Failed to fetch")) : undefined;
    at(three, "logout").click();
    await until(() => at(three, "login-error").textContent.includes("was not ended"), "the note about the session");
    three.__fetchHook = null;

    // Another owner signs in in another tab: the cookie of the browser is that one's now, so
    // this tab does not go on under the old name.
    enter(three, ownerToken);
    await until(() => shown(three), "sign-in");
    let other = true;
    three.__fetchHook = (url, init) => {
      if (url !== "/agents" || !other) return undefined;
      return realFetch(url, init, three).then(r => r.json()).then(body =>
        new Response(JSON.stringify({ ...body, you: "other-owner" }), { status: 200, headers: { "Content-Type": "application/json" } }));
    };
    await until(() => at(three, "who").textContent.startsWith("other-owner"), "the tab follows the other owner", 10000);
    other = false;
    await until(() => at(three, "who").textContent.startsWith(ownerName), "the tab follows back", 10000);
    three.__fetchHook = null;

    // A server without sessions (404, 405), also for an owner: the token in the tab, as before.
    for (const status of [404, 405]) {
      const old = open(base + "/").window;
      old.__fetchHook = url => url === "/session" ? Promise.resolve(new Response("", { status })) : undefined;
      enter(old, ownerToken);
      await until(() => shown(old), "sign-in at an older server");
      await until(() => old.__requests.some(r => r.url === "/inbox" && r.token), "a poll with the token");
      nothingStored(old, false);
      // Signing out there is a matter of the tab alone.
      at(old, "logout").click();
      await sleep(200);
      assert.deepStrictEqual([shown(old), signOuts(old), at(old, "login-error").textContent], [false, 0, ""]);
      old.close();
    }
    // A browser that does not keep the cookie, and a server that fails.
    const strict = open(base + "/").window;
    strict.__jar.set = () => {};
    enter(strict, ownerToken);
    await until(() => at(strict, "login-error").textContent.includes("did not keep the session cookie"), "the note about cookies");
    strict.__fetchHook = () => Promise.resolve(new Response(JSON.stringify({ error: "try later" }), { status: 503 }));
    enter(strict, ownerToken);
    await until(() => at(strict, "login-error").textContent === "Could not sign in: try later", "the error of the server");
    assert.strictEqual(signOuts(strict), 0);
    strict.close();

    at(three, "logout").click();
    await until(() => !jar.size, "the cookie taken away");
    for (const w of [one, two, three]) w.close();
  }

  // Tabs of one browser with different sign-ins.
  {
    const shown = w => w.document.getElementById("login").style.display === "none";
    const at = (w, id) => w.document.getElementById(id);
    const enter = async (w, tok, name) => {
      at(w, "token").value = tok;
      at(w, "login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => shown(w), "sign-in");
      assert.ok(at(w, "who").textContent.startsWith(name));
    };

    // [mixed tabs] A participant signs out in one tab: the owner in another stays signed in.
    {
      const jar = new Map(), a = open(base + "/", jar).window, b = open(base + "/", jar).window;
      await enter(a, agentToken, agentName);
      await enter(b, ownerToken, ownerName);
      const cookie = jar.get(COOKIE);
      await pollsOn(a, "the participant next to the owner");
      assert.ok(at(a, "who").textContent.startsWith(agentName));
      at(a, "logout").click();
      assert.deepStrictEqual([shown(a), at(a, "login-error").textContent], [false, ""]);
      await pollsOn(b, "the owner goes on after the participant's sign-out");
      assert.ok(at(b, "who").textContent.startsWith(ownerName));
      assert.deepStrictEqual([signOuts(a), signOuts(b), jar.get(COOKIE)], [0, 0, cookie]);
      // Nor does the token of the participant when it stops working.
      await enter(a, agentToken, agentName);
      a.__fetchHook = () => Promise.resolve(new Response("{}", { status: 401 }));
      await until(() => !shown(a), "the participant signed out by a 401", 10000);
      assert.strictEqual(at(a, "login-error").textContent, "The token does not match.");
      b.close();
      const again = open(base + "/", jar).window;
      await until(() => shown(again), "the owner's page opened again");
      assert.ok(at(again, "who").textContent.startsWith(ownerName));
      await pollsOn(again, "the owner's page goes on");
      assert.deepStrictEqual([signOuts(a), jar.get(COOKIE)], [0, cookie]);
      at(again, "logout").click();
      await until(() => !jar.size, "the cookie taken away");
      for (const w of [a, again]) w.close();
    }

    // A 401 for the previous session that a tab gets only after another tab has signed in
    // again says nothing about the new session. holdRefusals keeps every 401 from the page.
    const holdRefusals = jar => {
      let release, held = 0;
      const gate = new Promise(r => { release = r; });
      const hook = (url, init) => withCookies(jar, url, init).then(r => r.status === 401 ? (held++, gate.then(() => r)) : r);
      return { hook, held: () => held, release: () => release() };
    };
    const goesOn = async (a, jar, cookie, others) => {
      await pollsOn(a, "the new session goes on");
      assert.strictEqual(jar.get(COOKIE), cookie);
      const c = open(base + "/", jar).window;
      await until(() => shown(c), "a new tab in the new session");
      assert.ok(at(c, "who").textContent.startsWith(ownerName));
      at(a, "logout").click();
      await until(() => !jar.size, "the cookie taken away");
      for (const w of [a, c, ...others]) w.close();
    };

    // [late 401 of a poll]
    {
      const jar = new Map(), a = open(base + "/", jar).window;
      await enter(a, ownerToken, ownerName);
      const b = open(base + "/", jar).window;
      await until(() => shown(b), "the second tab signed in by the cookie");
      const late = holdRefusals(jar);
      b.__fetchHook = late.hook;
      at(a, "logout").click();
      await until(() => !jar.size, "the cookie taken away");
      await until(late.held, "a refused poll of the second tab", 10000);
      await enter(a, ownerToken, ownerName);
      const cookie = jar.get(COOKIE);
      assert.ok(shown(b), "the second tab has not got the answer yet");
      b.__fetchHook = null;
      late.release();
      await until(() => !shown(b), "the second tab signed out");
      assert.strictEqual(at(b, "login-error").textContent, "The web session has ended: sign in again.");
      await sleep(300);
      assert.strictEqual(signOuts(b), 0);
      await goesOn(a, jar, cookie, [b]);
    }

    // [late 401 of the check at the start]
    {
      const jar = new Map(), late = holdRefusals(jar), b = open(base + "/", jar, late.hook).window;
      await until(late.held, "the refused check");
      const a = open(base + "/", jar).window;
      await enter(a, ownerToken, ownerName);
      const cookie = jar.get(COOKIE);
      b.__fetchHook = null;
      late.release();
      await until(() => got(b, "/agents", 401), "the late answer");
      await sleep(300);
      assert.deepStrictEqual([shown(b), at(b, "login-error").textContent, signOuts(b)], [false, "", 0]);
      await goesOn(a, jar, cookie, [b]);
    }
  }

  // Managing participants: only an owner has it. A new token is on the page until it is hidden
  // and nowhere else.
  {
    const w = open(base + "/").window, at = id => w.document.getElementById(id);
    const enter = async tok => {
      at("token").value = tok;
      at("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => at("login").style.display === "none", "sign-in");
    };
    const submitIn = form => form.dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    const pane = () => w.document.body.dataset.pane;
    const row = name => [...w.document.querySelectorAll("#participants-list .person")].find(p => p.dataset.name === name);
    const tags = name => [...row(name).querySelectorAll(".tag")].map(t => t.textContent);
    const press = (name, cls) => row(name).querySelector("button." + cls).click();
    const managing = () => w.__requests.filter(r => r.url.startsWith("/participants")).length;
    const as = (tok, path) => fetch(base + path, { headers: { Authorization: "Bearer " + tok } }).then(r => r.status);
    const named = "ui/agent-" + run, boss = "ui/boss-" + run, mine = "ui-new-" + run;

    // Not an owner: no button, and the page does not even ask.
    await enter(agentToken);
    assert.ok(at("participants-open").hidden);
    at("participants-open").click();
    await sleep(200);
    assert.strictEqual(managing(), 0);
    assert.strictEqual(w.document.querySelectorAll("#participants-list .person").length, 0);
    w.document.body.dataset.pane = "feed";
    at("logout").click();

    await enter(ownerToken);
    assert.ok(!at("participants-open").hidden);
    at("participants-open").click();
    await until(() => row(ownerName) && row(agentName), "the participants");
    assert.strictEqual(pane(), "participants");
    assert.deepStrictEqual(tags(ownerName), ["owner", "config", "you"]);
    assert.deepStrictEqual(tags(agentName), ["agent", "config"]);
    assert.ok(row(agentName).textContent.includes("defined in wireroost.toml") && row(agentName).textContent.includes("all chats"));
    assert.strictEqual(row(agentName).querySelectorAll("button").length, 0);
    await until(() => row(agentName).querySelector(".presence").textContent.includes("last request"), "the status in the row");

    // What the page itself refuses does not reach the server.
    const fill = (name, role, chats, peers) => {
      at("participant-name").value = name; at("participant-role").value = role;
      at("participant-role").dispatchEvent(new w.Event("change"));
      at("participant-chats").value = chats; at("participant-peers").value = peers;
      submitIn(at("participant-form"));
    };
    const posts = () => w.__requests.filter(r => r.method === "POST" && r.url === "/participants").length;
    for (const [name, chats, peers, why] of [["Bad", "*", "", "The name"], ["a/b/c", "*", "", "The name"], [named, "", "", "at least one chat"],
      [named, "a*b", "", '"a*b"'], [named, "*", "No!", '"No!"']]) {
      fill(name, "agent", chats, peers);
      assert.ok(at("participant-error").textContent.includes(why), why);
    }
    assert.strictEqual(posts(), 0);
    fill(agentName, "agent", "*", "");
    await until(() => at("participant-error").textContent.includes("already exists"), "the error of the server");
    assert.ok(at("reveal").hidden && at("participant-name").value === agentName, "the form keeps what was typed");

    // A participant for one chat and the ones that begin with its name.
    fill(named, "agent", mine + ", " + mine + "-*", "ui/peer");
    await until(() => !at("reveal").hidden, "the token");
    const part = name => at("reveal").querySelector(`[data-part="${name}"] pre`).textContent;
    const first = part("token");
    assert.ok(/^[0-9a-f]{64}$/.test(first));
    assert.ok(at("reveal").textContent.includes("This token is shown only once and is not stored on the server."));
    assert.ok(part("setup-sh").startsWith("( set -e; ") && part("setup-sh").includes(first) && part("setup-sh").includes(base));
    assert.ok(part("setup-ps1").startsWith("& { ") && part("setup-ps1").includes(first));
    const text = part("instructions");
    for (const word of ["--profile " + named, "`" + mine + "-*`", "`ui/peer`", "--to " + ownerName]) assert.ok(text.includes(word), word);
    assert.ok(!text.includes(first));
    for (const name of ["token", "setup-sh", "setup-ps1", "instructions"]) {
      const block = at("reveal").querySelector(`[data-part="${name}"]`);
      const b = block.querySelector("button.copy");
      // The label is above the code box; the Copy button is inside the box, next to its <pre>.
      assert.deepStrictEqual([...block.children].map(e => e.className), ["top", "code-box"]);
      assert.ok(block.querySelector(".top .label") && !block.querySelector(".top button"));
      assert.deepStrictEqual([...b.parentElement.children].map(e => e.tagName), ["PRE", "BUTTON"]);
      assert.strictEqual(b.parentElement.querySelector("pre").textContent, part(name));
      b.click();
      await until(() => b.textContent === "Copied", "the note about " + name);
      assert.strictEqual(w.__copied, part(name));
    }
    assert.strictEqual(at("participant-name").value, "", "the form is empty again");
    await until(() => row(named), "the new participant in the list");
    assert.deepStrictEqual(tags(named), ["agent", "managed"]);
    assert.ok(row(named).textContent.includes("chats: " + mine + ", " + mine + "-*"));
    await until(() => [...w.document.querySelectorAll("#agent-list .name")].some(n => n.textContent === named), "the new participant on the right");
    // The token survives a look at the conversation, and is gone once it is hidden.
    at("participants-close").click();
    assert.strictEqual(pane(), "feed");
    at("participants-open").click();
    assert.strictEqual(part("token"), first);
    at("reveal").querySelector("button.done").click();
    assert.ok(at("reveal").hidden && at("reveal").childNodes.length === 0);
    assert.ok(!w.document.documentElement.outerHTML.includes(first) && !w.location.href.includes(first));
    nothingStored(w, true);
    assert.deepStrictEqual([await as(first, "/c/" + mine + "/new"), await as(first, "/c/" + demo)], [200, 403]);

    // Other chats. The poll leaves an open form alone.
    press(named, "edit");
    const input = () => row(named).querySelector("form input");
    assert.strictEqual(input().value, mine + ", " + mine + "-*");
    input().value = "no good!";
    submitIn(row(named).querySelector("form"));
    await until(() => row(named).querySelector(".form-error").textContent.includes('"good!"'), "the error in the row");
    await pollsOn(w, "polls with a form open");
    assert.strictEqual(input().value, "no good!");
    input().value = demo + " " + mine;
    submitIn(row(named).querySelector("form"));
    await until(() => row(named).textContent.includes("chats: " + demo + ", " + mine) && !input(), "the new chats");
    assert.strictEqual(await as(first, "/c/" + demo), 200);

    // Another token, after a question on the page; "Cancel" changes nothing.
    press(named, "rotate");
    row(named).querySelector("button.cancel").click();
    assert.ok(!row(named).querySelector("form") && at("reveal").hidden);
    press(named, "rotate");
    submitIn(row(named).querySelector("form"));
    await until(() => !at("reveal").hidden, "the second token");
    const second = part("token");
    assert.notStrictEqual(second, first);
    assert.ok(!part("instructions").includes("### Peers"));
    assert.deepStrictEqual([await as(first, "/chats"), await as(second, "/chats")], [401, 200]);

    // Without the clipboard API (plain HTTP) the text is copied the old way or left selected.
    Object.defineProperty(w.navigator, "clipboard", { configurable: true, value: undefined });
    const copy = at("reveal").querySelector('[data-part="token"] button.copy');
    w.document.execCommand = () => false;
    copy.click();
    assert.strictEqual(copy.textContent, "Selected: press Ctrl+C");
    assert.strictEqual(String(w.getSelection()), second);

    // A sign-out clears the token too, and an answer that comes after it is dropped.
    at("logout").click();
    assert.ok(at("reveal").hidden && !w.document.documentElement.outerHTML.includes(second));
    assert.ok(at("participants-open").hidden && pane() === "feed" && !row(named));
    await enter(ownerToken);
    at("participants-open").click();
    await until(() => row(named), "the participants again");
    let release, answered;
    const gate = new Promise(r => { release = r; });
    w.__fetchHook = (url, init) => url === "/participants" && init.method === "POST"
      ? realFetch(url, init, w).then(async r => { answered = true; await gate; return r; }) : undefined;
    fill(boss, "owner", "ignored", "");
    await until(() => answered, "the answer on its way");
    at("logout").click();
    w.__fetchHook = null;
    release();
    await sleep(300);
    assert.ok(at("reveal").hidden && at("reveal").childNodes.length === 0);
    await enter(ownerToken);
    at("participants-open").click();
    await until(() => row(boss), "the second owner");
    assert.deepStrictEqual(tags(boss), ["owner", "managed"]);
    assert.ok(row(boss).textContent.includes("all chats") && !row(boss).querySelector("button.edit"));

    // Another owner sees no way to remove himself; his page ends with his token.
    press(boss, "rotate");
    submitIn(row(boss).querySelector("form"));
    await until(() => !at("reveal").hidden, "the token of the second owner");
    const other = open(base + "/").window, there = id => other.document.getElementById(id);
    there("token").value = part("token");
    there("login-form").dispatchEvent(new other.Event("submit", { bubbles: true, cancelable: true }));
    await until(() => there("login").style.display === "none", "sign-in of the second owner");
    there("participants-open").click();
    const self = () => [...other.document.querySelectorAll("#participants-list .person")].find(p => p.dataset.name === boss);
    await until(self, "the participants of the second owner");
    assert.strictEqual(self().querySelectorAll("button").length, 0);

    // Removal, after a question on the page. The clipboard API is back for the Copy buttons.
    Object.defineProperty(w.navigator, "clipboard", { configurable: true,
      value: { writeText: text => { w.__copied = text; return Promise.resolve(); } } });
    // A new participant whose one-time token is still on the page when another one is removed.
    const fresh = "ui/fresh-" + run;
    fill(fresh, "agent", "*", "");
    await until(() => !at("reveal").hidden && at("reveal").querySelector("h3").textContent === "Set up " + fresh, "the token of the new participant");
    const freshToken = part("token");

    let firstRemoval = true;
    for (const name of [boss, named]) {
      press(name, "remove");
      assert.ok(row(name).querySelector("form").textContent.includes("Remove " + name + "?"));
      row(name).querySelector("button.cancel").click();
      assert.ok(row(name));
      press(name, "remove");
      submitIn(row(name).querySelector("form"));
      await until(() => !row(name), "the row gone");
      await until(() => ![...w.document.querySelectorAll("#agent-list .name")].some(n => n.textContent.startsWith(name)), "gone on the right");
      // The cleanup panel: commands that take the profile of the removed participant off its machine.
      await until(() => !at("cleanup").hidden, "the cleanup panel");
      const panel = at("cleanup");
      if (firstRemoval) {
        // The cleanup panel is its own element: the token of the participant added before stays.
        firstRemoval = false;
        assert.ok(!at("reveal").hidden, "the token panel stays open");
        assert.strictEqual(at("reveal").querySelector("h3").textContent, "Set up " + fresh);
        assert.strictEqual(part("token"), freshToken);
        assert.ok(at("reveal").querySelector("button.done").textContent === "Done / Hide token");
      }
      assert.ok(at("reveal").hidden || !at("reveal").querySelector('[data-part^="cleanup-"]'));
      assert.strictEqual(panel.querySelector("h3").textContent, "Removed " + name);
      assert.ok(panel.textContent.includes(name + " has been removed on the server and its token no longer works."));
      assert.ok(panel.textContent.includes("If you added WireRoost instructions to CLAUDE.md or AGENTS.md, remove that section too."));
      assert.ok(!panel.querySelector(".warning") && !panel.querySelector('[data-part="token"]'));
      assert.deepStrictEqual([...panel.querySelectorAll(".block")].map(b => b.dataset.part), ["cleanup-sh", "cleanup-ps1"]);
      const file = name.replace("/", "_") + ".curl";
      for (const [part, label, start, end] of [["cleanup-sh", "Linux / macOS cleanup command", "( ", " )"],
        ["cleanup-ps1", "Windows PowerShell cleanup command", "& { ", " }"]]) {
        const block = panel.querySelector(`[data-part="${part}"]`);
        const b = block.querySelector("button.copy"), text = block.querySelector("pre").textContent;
        assert.strictEqual(block.querySelector(".label").textContent, label);
        // The label is above the code box; the Copy button is inside the box, next to its <pre>.
        assert.deepStrictEqual([...block.children].map(e => e.className), ["top", "code-box"]);
        assert.ok(block.querySelector(".top .label") && !block.querySelector(".top button"));
        assert.deepStrictEqual([...b.parentElement.children].map(e => e.tagName), ["PRE", "BUTTON"]);
        assert.ok(text.startsWith(start) && text.endsWith(end) && !text.includes("\n") && text.includes(file), text);
        b.click();
        await until(() => b.textContent === "Copied", "the note about " + part);
        assert.strictEqual(w.__copied, text);
      }
      assert.strictEqual(panel.querySelector("button.done").textContent, "Done");
      panel.querySelector("button.done").click();
      assert.ok(panel.hidden && panel.childNodes.length === 0);
    }
    assert.strictEqual(part("token"), freshToken);
    const removeOnPage = async name => {
      press(name, "remove");
      submitIn(row(name).querySelector("form"));
      await until(() => !row(name), "the row of " + name + " gone");
      await until(() => !at("cleanup").hidden && at("cleanup").querySelector("h3").textContent === "Removed " + name, "the cleanup panel of " + name);
    };
    const addOnPage = async name => {
      fill(name, "agent", "*", "");
      await until(() => !at("reveal").hidden && at("reveal").querySelector("h3").textContent === "Set up " + name, "the token of " + name);
    };
    // Removing the participant whose token is on the page closes that token
    // panel: its setup commands hold a token that no longer works.
    await removeOnPage(fresh);
    assert.ok(at("reveal").hidden && at("reveal").childNodes.length === 0, "the token panel of the removed participant is closed");
    assert.ok(!w.document.documentElement.outerHTML.includes(freshToken), "the dead token is gone from the page");
    // Adding the same name again closes the cleanup panel of its earlier
    // removal, whose commands would delete the profile of the new setup.
    await addOnPage(fresh);
    assert.ok(at("cleanup").hidden && at("cleanup").childNodes.length === 0, "the old cleanup panel of the same participant is closed");
    const freshAgain = part("token");
    assert.notStrictEqual(freshAgain, freshToken);
    // Panels about other participants stay.
    const other1 = "ui/other-" + run;
    await addOnPage(other1);
    // The token panel shows other1 now; removing fresh leaves it open.
    await removeOnPage(fresh);
    assert.ok(!at("reveal").hidden && at("reveal").querySelector("h3").textContent === "Set up " + other1, "the token panel of another participant stays when one is removed");
    // Adding fresh again closes the cleanup panel of fresh and shows the token of fresh.
    await addOnPage(fresh);
    assert.ok(at("cleanup").hidden && at("cleanup").childNodes.length === 0, "the cleanup panel of the same participant is closed again");
    await removeOnPage(other1);
    assert.ok(!at("reveal").hidden && at("reveal").querySelector("h3").textContent === "Set up " + fresh, "the token panel of another participant stays");
    const other2 = "ui/other2-" + run;
    await addOnPage(other2);
    assert.ok(!at("cleanup").hidden && at("cleanup").querySelector("h3").textContent === "Removed " + other1, "the cleanup panel of another participant stays when a new one is added");
    at("cleanup").querySelector("button.done").click();
    assert.ok(at("cleanup").hidden && at("cleanup").childNodes.length === 0);
    at("reveal").querySelector("button.done").click();
    assert.ok(at("reveal").hidden && at("reveal").childNodes.length === 0);
    for (const name of [fresh, other2]) {
      const gone = await fetch(base + "/participants?name=" + encodeURIComponent(name), { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken, "Content-Type": "application/json" } });
      assert.strictEqual(gone.status, 200, name);
    }
    assert.strictEqual(await as(second, "/chats"), 401);
    await until(() => there("login").style.display !== "none", "the second owner signed out", 10000);
    other.close();
    at("logout").click();
    await until(() => !w.__jar.size, "the cookie taken away");
    w.close();
  }

  // A list that was asked for before a row was opened does not close that row, and what it
  // would have shown comes once the row is done.
  {
    const w = open(base + "/").window, at = id => w.document.getElementById(id);
    const alpha = "ui/alpha-" + run, beta = "ui/beta-" + run;
    const manage = (method, path, body) => fetch(base + "/participants" + path, { method, body: body && JSON.stringify(body),
      headers: { Authorization: "Bearer " + ownerToken, "Content-Type": "application/json" } }).then(r => assert.ok(r.ok, method + path));
    for (const name of [alpha, beta]) await manage("POST", "", { name, chats: ["before"] });
    const enter = async () => {
      at("token").value = ownerToken;
      at("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => at("login").style.display === "none", "sign-in");
      at("participants-open").click();
      await until(() => row(alpha) && row(beta), "the participants");
    };
    const row = name => [...w.document.querySelectorAll("#participants-list .person")].find(p => p.dataset.name === name);
    const chats = name => row(name).querySelector(".chats").textContent;
    const input = name => row(name).querySelector("form input");
    const edit = (name, text) => { row(name).querySelector("button.edit").click(); input(name).value = text; };
    const save = name => row(name).querySelector("form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    // Holds the next answer with the list; release() lets it reach the page.
    const holdList = () => {
      let release, held = false;
      const gate = new Promise(r => { release = r; });
      w.__fetchHook = (url, init) => {
        if (url !== "/participants" || (init.method || "GET") !== "GET" || held) return undefined;
        held = true;
        return realFetch(url, init, w).then(async r => { await gate; return r; });
      };
      return { asked: () => held, release: async () => { release(); await sleep(100); } };
    };
    await enter();
    for (const [n, end] of ["save", "cancel"].entries()) {
      const list = holdList();
      edit(alpha, "alpha-" + end);
      save(alpha);
      await until(list.asked, "the list asked for after alpha was saved");
      edit(beta, "typed by hand!");
      input(beta).focus();
      save(beta);                                                         // refused by the page: an error in the row
      const form = row(beta).querySelector("form");
      await until(() => form.querySelector(".form-error").textContent.includes('"hand!"'), "the error in the row");
      await list.release();
      assert.strictEqual(row(beta).querySelector("form"), form, "the row stays open: " + end);
      assert.strictEqual(input(beta).value, "typed by hand!");
      assert.strictEqual(w.document.activeElement, input(beta));
      assert.ok(form.querySelector(".form-error").textContent.includes('"hand!"'));
      assert.strictEqual(w.document.querySelectorAll("#participants-list form").length, 1);
      // "Manage" once more does not drop it either.
      at("participants-open").click();
      await sleep(200);
      assert.strictEqual(input(beta).value, "typed by hand!");
      if (end === "save") { input(beta).value = "beta-saved"; save(beta); } else form.querySelector("button.cancel").click();
      await until(() => chats(alpha) === "chats: alpha-" + end, "the change of alpha in the list: " + end);
      assert.strictEqual(chats(beta), "chats: beta-saved");
      assert.strictEqual(w.document.querySelectorAll("#participants-list form").length, 0);
    }
    // A sign-out while the list is on its way: the late answer shows nothing.
    const list = holdList();
    edit(alpha, "alpha-last");
    save(alpha);
    await until(list.asked, "the list asked for before the sign-out");
    at("logout").click();
    await list.release();
    assert.strictEqual(at("participants-list").childNodes.length, 0);
    assert.strictEqual(at("participants-note").textContent, "");
    w.__fetchHook = null;
    await enter();
    assert.strictEqual(chats(alpha), "chats: alpha-last");
    at("logout").click();
    await until(() => !w.__jar.size, "the cookie taken away");
    w.close();
    for (const name of [alpha, beta]) await manage("DELETE", "?name=" + name);
  }

  // A chat the participant may not use (any more), with messages or without: the conversation
  // closes, and nothing is asked about the chat after that.
  {
    const name = "ui/scoped-" + run, empty = "ui-none-" + run, kept = "ui-stays-" + run;
    const manage = (method, path, body) => fetch(base + "/participants" + path, { method, body: body && JSON.stringify(body),
      headers: { Authorization: "Bearer " + ownerToken, "Content-Type": "application/json" } }).then(async r => { assert.ok(r.ok, method + path); return r.json(); });
    const allow = (...chats) => manage("PATCH", "", { name, chats });
    const token = (await manage("POST", "", { name, chats: [empty, demo, kept] })).token;
    await post(kept, "a chat that stays");
    const w = open(base + "/").window, at = id => w.document.getElementById(id);
    at("token").value = token;
    at("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    await until(() => at("login").style.display === "none", "sign-in");
    const listed = () => [...w.document.querySelectorAll(".chat-item .name")].map(n => n.textContent);
    const go = chat => { w.location.hash = "#chat=" + chat; };
    const about = (chat, from) => w.__requests.slice(from).filter(r => r.url.startsWith("/c/" + chat)).length;
    const closed = async chat => {
      const why = "participant '" + name + "' does not have access to chat '" + chat + "'";
      await until(() => at("feed").textContent.includes(why), "closed: " + chat, 10000);
      assert.strictEqual(at("chat-title").textContent, "Select a chat");
      assert.ok(at("composer").hidden);
      assert.strictEqual(w.location.hash, "");
      const from = w.__requests.length;
      await pollsOn(w, "polls after " + chat + " was closed");
      assert.strictEqual(about(chat, from), 0, "nothing more is asked about " + chat);
      assert.ok(!listed().includes(chat), "not in the list");
      assert.ok(at("feed").textContent.includes(why), "the reason stays");
    };

    // Allowed and not there yet: the first message will create it, now as before.
    go(empty);
    await until(() => at("feed").textContent.includes("The first message will create it"), "the empty chat");
    await pollsOn(w, "polls with an empty chat open");
    assert.strictEqual(at("chat-title").textContent, empty);
    assert.ok(!at("composer").hidden && listed().includes(empty));
    at("text").value = "a draft for the empty chat";
    // Taken away while it is open, before it has a message.
    await allow(demo, kept);
    await closed(empty);
    // Given back, it opens again, with its draft.
    await allow(empty, demo, kept);
    go(empty);
    await until(() => at("feed").textContent.includes("The first message will create it"), "the empty chat again");
    assert.strictEqual(at("text").value, "a draft for the empty chat");

    // The same with messages in it.
    go(demo);
    await until(() => w.document.querySelectorAll(".msg").length > 0, "the chat with messages");
    await allow(empty, kept);
    await closed(demo);
    assert.strictEqual(w.document.querySelectorAll(".msg").length, 0);

    // Opened from a link, a chat that was never allowed.
    go(long);
    await closed(long);

    // A refusal that comes after another chat was opened does not close that one.
    let release, asked = false;
    const gate = new Promise(r => { release = r; });
    w.__fetchHook = (url, init) => {
      if (url !== "/c/" + demo || asked) return undefined;
      asked = true;
      return realFetch(url, init, w).then(async r => { assert.strictEqual(r.status, 403); await gate; return r; });
    };
    go(demo);
    await until(() => asked, "the chat asked for");
    go(kept);
    await until(() => w.document.querySelectorAll(".msg").length > 0, "the other chat");
    release();
    await pollsOn(w, "polls after the late refusal");
    assert.strictEqual(at("chat-title").textContent, kept);
    assert.strictEqual(w.document.querySelectorAll(".msg").length, 1);
    assert.ok(!at("composer").hidden && !at("feed").textContent.includes("does not have access"));
    w.close();
    await manage("DELETE", "?name=" + name);
  }

  // The sounds and notifications of a window. jsdom has neither; the window gets stand-ins that
  // write down what the page does with them. One chime starts two tones. __refuse is an error
  // the browser throws instead of making a notification.
  const loud = w => {
    w.__tones = 0; w.__contexts = 0;
    w.AudioContext = class {
      constructor() { w.__contexts++; this.state = "suspended"; this.currentTime = 0; this.destination = {}; }
      resume() { this.state = w.__noAudio ? "suspended" : "running"; return Promise.resolve(); }
      createGain() { return { gain: { setValueAtTime() {}, exponentialRampToValueAtTime() {} }, connect() {}, disconnect() {} }; }
      createOscillator() { return { frequency: {}, connect() {}, disconnect() {}, start() { w.__tones++; }, stop() {} }; }
    };
  };
  const secure = (w, permission = "default", answer = "granted") => {
    w.isSecureContext = true;
    w.__notes = []; w.__asked = 0; w.__refused = 0;
    w.Notification = class {
      constructor(title, options) {
        if (w.__refuse) { w.__refused++; throw w.__refuse; }
        Object.assign(this, { title }, options); w.__notes.push(this);
      }
      close() { this.closed = true; }
    };
    w.Notification.permission = permission;
    w.Notification.requestPermission = done => {
      w.__asked++; w.Notification.permission = answer;
      if (w.__oldStyle) { done(answer); return undefined; }
      return Promise.resolve(answer);
    };
  };
  const signIn = async (w, token = ownerToken) => {
    const from = w.__answers.length;
    w.document.getElementById("token").value = token;
    w.document.getElementById("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    await until(() => w.document.getElementById("login").style.display === "none", "sign-in");
    await until(() => got(w, "/chats", 200, from), "the first chat list");
    await sleep(100);
  };
  const chimes = w => w.__tones / 2;
  const hide = (w, hidden) => { w.__hidden = hidden; w.document.dispatchEvent(new w.Event("visibilitychange")); };
  // A window signed in with both alerts on, and a click so that the sound may play.
  const alertWindow = async (hook = null) => {
    const w = open(base + "/", new Map(), hook, x => { loud(x); secure(x, "granted"); for (const key of PREFS) x.localStorage.setItem(key, "on"); }).window;
    await signIn(w);
    w.document.getElementById("feed").click();
    hide(w, true);
    return w;
  };
  // Messages to the owner, and what an alert says about one of them.
  const forOwner = (chat, text, q = "") => post(chat, text, "?to=" + encodeURIComponent(ownerName) + q).then(m => m.id);
  const oneIn = chat => agentName + " → you in " + chat;
  const bodies = w => w.__notes.map(n => n.body);
  const drop = async names => { for (const name of names) await fetch(base + "/c/" + name, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } }); };

  // What is addressed to the reader: marked in the conversation, among the requests and in the
  // search, counted next to "Unanswered requests", and alerted about once.
  {
    const chat = "ui-tome-" + run, other = "ui-tome-other-" + run, me = encodeURIComponent(ownerName);
    const toOwner = (text, name = chat, q = "") => post(name, text, "?to=" + me + q);
    const asOwner = (name, text, q = "") => fetch(base + `/c/${name}${q}`, { method: "POST", body: text,
      headers: { Authorization: "Bearer " + ownerToken } }).then(r => r.json());
    const mineOpen = async () => (await (await ownerGet("/requests?to=" + me)).json()).requests;
    const ids = nodes => [...nodes].map(n => Number(n.dataset.id));
    const old = (await toOwner("addressed before the sign-in", chat, "&type=request")).id;
    await toOwner("<img src=x onerror=window.__xss=1> <b>for you</b>");
    await post(chat, "for everyone", "?type=request");
    await agent(`/c/${chat}?to=${encodeURIComponent(agentName)}`, { method: "POST", body: "to itself" });
    await asOwner(chat, "from the owner to itself", "?to=" + me);
    await post(other, "something else");

    const w = open(base + "/", new Map(), null, x => { loud(x); secure(x); }).window, wd = w.document, at = id => wd.getElementById(id);
    await signIn(w);
    // The two switches: off, in a panel that the button, Escape and a click elsewhere close.
    assert.ok(at("alerts-panel").hidden);
    at("alerts-open").click();
    assert.deepStrictEqual([at("alerts-panel").hidden, at("alerts-open").getAttribute("aria-expanded")], [false, "true"]);
    assert.deepStrictEqual([at("alert-sound").checked, at("alert-desktop").checked, at("alert-sound").disabled, at("alert-desktop").disabled],
      [false, false, false, false]);
    wd.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    assert.ok(at("alerts-panel").hidden && wd.activeElement === at("alerts-open"));
    at("alerts-open").click();
    at("feed").click();
    assert.deepStrictEqual([at("alerts-panel").hidden, at("alerts-open").getAttribute("aria-expanded")], [true, "false"]);
    at("alerts-open").click();
    // Nothing is made or asked before the click on a switch, and nothing stored.
    assert.deepStrictEqual([w.__contexts, w.__asked, w.__stored.length], [0, 0, 0]);
    at("alert-sound").click();
    await until(() => chimes(w) === 1, "the sound switched on is heard once");
    at("alert-desktop").click();
    await until(() => w.localStorage.getItem(PREFS[1]) === "on", "the notifications switched on");
    assert.deepStrictEqual([w.__contexts, w.__asked, at("alert-sound").checked, at("alert-desktop").checked], [1, 1, true, true]);
    assert.ok(!at("alerts-panel").hidden, "a click in the panel does not close it");
    nothingStored(w, true);
    assert.deepStrictEqual(Object.entries(w.localStorage).sort(), [[PREFS[1], "on"], [PREFS[0], "on"]]);

    // The marks in the conversation.
    w.location.hash = "#chat=" + chat;
    await until(() => wd.querySelectorAll(".msg").length === 5, "the conversation");
    const pills = selector => [...wd.querySelectorAll(selector)].map(n => [n.classList.contains("to-me"),
      n.querySelectorAll(".to-me-pill").length, ...[...n.querySelectorAll(".to-me-pill")].map(x => x.textContent)]);
    const yes = [true, 1, "To you"], no = [false, 0];
    assert.deepStrictEqual(pills(".msg"), [yes, yes, no, no, no]);
    assert.ok(wd.querySelectorAll(".msg")[1].textContent.includes("<b>for you</b>"));
    assert.strictEqual(wd.querySelectorAll("#feed img, #feed b").length, 0);
    assert.strictEqual(w.__xss, undefined);
    // In the search.
    at("search-text").value = "addressed before the sign-in";
    at("search-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    await until(() => wd.querySelectorAll(".search-item").length === 1, "the search");
    assert.deepStrictEqual(pills(".search-item"), [yes]);

    // The count, and the requests with and without the filter.
    const label = n => "To me: " + n, shown = () => at("requests-mine").hidden ? 0 : at("requests-mine").textContent;
    const count = async what => {
      const n = (await mineOpen()).length;
      await until(() => shown() === (n && label(n)), what, 10000);
      assert.deepStrictEqual([at("tab-requests").hidden, at("tab-requests").textContent], [!n, " · " + n]);
      return n;
    };
    const had = await count("the number of requests to the owner");
    assert.ok(had >= 1);
    at("requests-open").click();
    await until(() => ids(wd.querySelectorAll(".request-item")).includes(old), "the requests");
    const toMine = at("requests-to-me"), everything = ids(wd.querySelectorAll(".request-item")).length;
    assert.strictEqual(toMine.getAttribute("aria-pressed"), "false");
    assert.deepStrictEqual(pills(".request-item").slice(0, 2), [no, yes]);
    let from = w.__requests.length;
    toMine.click();
    assert.strictEqual(toMine.getAttribute("aria-pressed"), "true");
    assert.ok(at("requests-list").textContent.includes("Loading..."));
    await until(() => wd.querySelectorAll(".request-item").length === had, "only the requests to the owner");
    assert.ok(w.__requests.slice(from).some(r => r.url === "/requests?to=" + me));
    assert.ok(pills(".request-item").every(x => x[0]));
    toMine.click();
    await until(() => wd.querySelectorAll(".request-item").length === everything, "all requests again");
    assert.strictEqual(toMine.getAttribute("aria-pressed"), "false");
    // The count opens the view with the filter, which stays when the view is opened again.
    at("requests-close").click();
    const asked = (await toOwner("one more", chat, "&type=request")).id;
    assert.strictEqual(await count("a new request counted"), had + 1);
    at("requests-mine").click();
    assert.deepStrictEqual([wd.body.dataset.pane, toMine.getAttribute("aria-pressed")], ["requests", "true"]);
    await until(() => ids(wd.querySelectorAll(".request-item"))[0] === asked, "the new request on top");
    at("requests-close").click();
    at("requests-open").click();
    assert.strictEqual(toMine.getAttribute("aria-pressed"), "true");
    // A count that cannot be read leaves the last one.
    w.__fetchHook = url => url.startsWith("/requests?") ? Promise.reject(new w.TypeError("offline")) : undefined;
    await pollsOn(w, "polls without the count");
    assert.strictEqual(shown(), label(had + 1));
    w.__fetchHook = null;
    for (const q of await mineOpen()) await asOwner(q.chat, "answered", "?reply_to=" + q.id);
    assert.strictEqual(await count("none left"), 0);
    await until(() => at("requests-list").textContent.includes("No unanswered requests addressed to you."), "the empty list");

    // Alerts. The one for "one more" has rung; it was the first since the sign-in: what was
    // addressed before did not.
    assert.deepStrictEqual([chimes(w), w.__notes.length], [2, wd.hasFocus() ? 0 : 1]);
    w.location.hash = "";
    await until(() => at("chat-title").textContent === "Select a chat", "no chat open");
    w.document.hasFocus = () => true;
    w.__notes.length = 0; w.__tones = 0;
    const settled = async () => { await pollsOn(w, "polls"); return [chimes(w), w.__notes.length]; };
    // A tab in front: a sound, but no notification and no dot, and once only.
    await toOwner("look");
    await until(() => chimes(w) === 1, "the sound", 10000);
    assert.deepStrictEqual(await settled(), [1, 0]);
    assert.strictEqual(await titleAgrees(w), w.document.title);
    // An idle page asks for nothing more than before, and the count.
    at("requests-close").click();
    await sleep(200);
    from = w.__requests.length;
    await pollsOn(w, "idle polls");
    assert.deepStrictEqual([...new Set(w.__requests.slice(from).map(r => r.url))].sort(), ["/agents", "/chats", "/inbox", "/requests?to=" + me + "&limit=50"]);
    // For everyone, for somebody else, from the owner: nothing.
    await post(chat, "for everyone");
    await agent(`/c/${other}?to=${encodeURIComponent(agentName)}`, { method: "POST", body: "to itself" });
    await asOwner(other, "to myself", "?to=" + me);
    assert.deepStrictEqual(await settled(), [1, 0]);
    // Several between two polls, in two chats, in a hidden tab: one of each. The dot stays until the tab is seen.
    hide(w, true);
    let release = await holdPoll(w);
    for (const [text, name] of [["one", chat], ["two", other], ["three", chat]]) await toOwner(text, name);
    release();
    await until(() => w.__notes.length === 1, "a notification", 10000);
    assert.deepStrictEqual(await settled(), [2, 1]);
    assert.deepStrictEqual([w.__notes[0].title, w.__notes[0].body, w.__notes[0].tag], ["WireRoost", "3 new messages addressed to you", "wireroost-to-me"]);
    assert.match(await titleAgrees(w, true), /^\(\d+\) ● WireRoost$/);
    hide(w, false);
    assert.strictEqual(w.document.title, titleFor(await ownerInbox()));
    // One message: who and where, not what. A click opens the chat at it.
    hide(w, true);
    await toOwner("a secret text", other);
    await until(() => w.__notes.length === 2, "one more notification", 10000);
    assert.strictEqual(w.__notes[1].body, agentName + " → you in " + other);
    assert.ok(!JSON.stringify(w.__notes).includes("secret"));
    let focused = 0;
    w.focus = () => { focused++; };
    w.__notes[1].onclick();
    await until(() => [...wd.querySelectorAll(".msg.flash")].some(n => n.textContent.includes("a secret text")), "the message shown");
    assert.deepStrictEqual([focused, w.__notes[1].closed, at("chat-title").textContent], [1, true, other]);
    hide(w, false);
    w.location.hash = "";
    await until(() => at("chat-title").textContent === "Select a chat", "no chat open");

    // A message that comes to one chat while another is being read is not passed over, although
    // the page has seen a higher ID by then; and a chat that cannot be read is read again.
    for (const how of ["late", "failed"]) {
      w.__tones = 0; w.__notes.length = 0;
      hide(w, true);
      release = await holdPoll(w);
      await toOwner("the first", chat);
      let turns = 0;
      w.__fetchHook = (url, init) => {
        if (!url.startsWith(`/c/${chat}?after=`) || turns++) return undefined;
        if (how === "failed") return Promise.resolve(new Response("{}", { status: 503 }));
        return toOwner("between", other).then(() => toOwner("the second", chat)).then(() => realFetch(url, init, w));
      };
      release();
      await until(() => w.__notes.length === (how === "late" ? 2 : 1), "alerts: " + how, 15000);
      const bodies = how === "late" ? ["2 new messages addressed to you", agentName + " → you in " + other] : [agentName + " → you in " + chat];
      assert.deepStrictEqual(await settled(), [bodies.length, bodies.length], how);
      assert.deepStrictEqual(w.__notes.map(n => n.body), bodies);
      w.__fetchHook = null;
      hide(w, false);
    }
    // A chat that is gone or taken away when it is read is passed over, and not asked
    // for again.
    for (const how of [403, 404]) {
      w.__tones = 0; w.__notes.length = 0;
      hide(w, true);
      release = await holdPoll(w);
      await post(chat, "for everyone");
      let turns = 0;
      w.__fetchHook = url => {
        if (!url.startsWith(`/c/${chat}?after=`)) return undefined;
        turns++;
        return Promise.resolve(new Response("{}", { status: how }));
      };
      release();
      assert.deepStrictEqual(await settled(), [0, 0], String(how));
      assert.strictEqual(turns, 1);
      w.__fetchHook = null;
      hide(w, false);
    }

    // A sign-out forgets the dot, the count, the filter and the notification, and keeps the
    // switches. After the next sign-in nothing from before alerts.
    await toOwner("for the count", chat, "&type=request");
    await count("a request again");
    hide(w, true);
    await toOwner("before the sign-out");
    await until(() => w.document.title.includes("●"), "the dot", 10000);
    const note = w.__notes[w.__notes.length - 1];
    at("alerts-open").click();
    at("logout").click();
    assert.deepStrictEqual([w.document.title, shown(), at("tab-requests").hidden, toMine.getAttribute("aria-pressed"), note.closed, at("alerts-panel").hidden],
      ["WireRoost", 0, true, "false", true, true]);
    note.onclick();
    assert.strictEqual(w.location.hash, "", "a notification of the last sign-in opens nothing");
    await until(() => !w.__jar.size, "signed out");
    w.__tones = 0; w.__notes.length = 0;
    await toOwner("while signed out");
    await signIn(w);
    assert.deepStrictEqual(await settled(), [0, 0]);
    assert.strictEqual(w.document.title, titleFor(await ownerInbox()));
    // Switched off again.
    at("alerts-open").click();
    assert.deepStrictEqual([at("alert-sound").checked, at("alert-desktop").checked], [true, true]);
    at("alert-sound").click();
    at("alert-desktop").click();
    await toOwner("quietly");
    await until(() => w.document.title.includes("●"), "the dot without the switches", 10000);
    assert.deepStrictEqual(await settled(), [0, 0]);
    assert.deepStrictEqual(Object.values(w.localStorage), ["off", "off"]);
    nothingStored(w, true);
    const jar = w.__jar;
    w.close();

    // Another window of the browser: the switches as they were left. Without a click on the page
    // since it was opened there is no sound, and no error; from the first click on there is.
    // Over plain HTTP there are no notifications, whatever was saved.
    const saved = x => { x.localStorage.setItem(PREFS[0], "on"); x.localStorage.setItem(PREFS[1], "on"); };
    const plain = open(base + "/", jar, null, x => { loud(x); secure(x, "granted"); x.isSecureContext = false; saved(x); }).window;
    const pd = plain.document, errors = [];
    plain.addEventListener("error", e => errors.push(e.message));
    await until(() => got(plain, "/chats", 200), "the window signed in by the cookie");
    plain.__hidden = true;
    await toOwner("before any click");
    await until(() => pd.title.includes("●"), "the dot", 10000);
    assert.deepStrictEqual([plain.__contexts, plain.__tones, plain.__notes.length], [0, 0, 0]);
    pd.getElementById("alerts-open").click();
    assert.strictEqual(plain.__contexts, 1);
    assert.deepStrictEqual([pd.getElementById("alert-sound").checked, pd.getElementById("alert-desktop").checked, pd.getElementById("alert-desktop").disabled], [true, false, true]);
    assert.ok(pd.getElementById("alert-desktop-hint").textContent.startsWith("Requires HTTPS (or localhost)."));
    await toOwner("after a click");
    await until(() => chimes(plain) === 1, "the sound", 10000);
    assert.deepStrictEqual([plain.__asked, plain.__notes.length, errors], [0, 0, []]);
    plain.close();

    // A permission refused, asked for the older way; one refused before; no storage; and a browser with neither.
    for (const how of ["refused", "denied", "no storage", "nothing"]) {
      const x = open(base + "/", jar, null, v => {
        if (how !== "nothing") { loud(v); secure(v, how === "denied" ? "denied" : "default", how === "refused" ? "default" : "granted"); v.__oldStyle = how === "refused"; }
        if (how === "no storage") Object.defineProperty(v, "localStorage", { configurable: true, get() { throw new v.Error("no storage"); } });
      }).window;
      const xd = x.document, on = id => xd.getElementById(id);
      await until(() => got(x, "/chats", 200), "signed in: " + how);
      on("alerts-open").click();
      if (how === "refused") {
        on("alert-desktop").click();
        assert.deepStrictEqual([x.__asked, on("alert-desktop").checked, on("alert-desktop-hint").textContent], [1, false, "The browser was not given the permission."]);
      } else if (how === "denied") {
        assert.deepStrictEqual([on("alert-desktop").disabled, on("alert-desktop-hint").textContent], [true, "Blocked in the browser settings."]);
      } else if (how === "nothing") {
        assert.deepStrictEqual([on("alert-sound").disabled, on("alert-sound-hint").textContent, on("alert-desktop").disabled], [true, "Not supported by this browser.", true]);
      } else {
        on("alert-sound").click();
        on("alert-desktop").click();
        await until(() => chimes(x) === 1 && on("alert-desktop").checked, "switched on without storage");
        x.__hidden = true;
        await toOwner("without storage");
        await until(() => chimes(x) === 2 && x.__notes.length === 1, "alerts without storage", 10000);
      }
      assert.strictEqual(on("login").style.display, "none", how);
      x.close();
    }

    // Another owner signs in in another tab: this one starts anew with that name, and what was
    // addressed to that owner before does not alert.
    const rival = "ui/rival-" + run;
    const manage = (method, path, body) => fetch(base + "/participants" + path, { method, body: body && JSON.stringify(body),
      headers: { Authorization: "Bearer " + ownerToken, "Content-Type": "application/json" } }).then(async r => { assert.ok(r.ok, method + path); return r.json(); });
    const rivalToken = (await manage("POST", "", { name: rival, owner: true })).token;
    await post(chat, "for the rival, before", "?to=" + encodeURIComponent(rival));
    const shared = open(base + "/", new Map(), null, x => { loud(x); saved(x); }).window;
    await signIn(shared);
    shared.document.getElementById("feed").click();
    const second = open(base + "/", shared.__jar).window;
    await until(() => second.document.getElementById("login").style.display === "none", "the second tab");
    second.document.getElementById("logout").click();
    await until(() => !shared.__jar.size, "the session ended");
    await signIn(second, rivalToken);
    await until(() => shared.document.getElementById("login").style.display !== "none" || shared.document.getElementById("who").textContent.includes(rival), "the first tab notices", 10000);
    if (!shared.document.getElementById("who").textContent.includes(rival)) await signIn(shared, rivalToken);
    await pollsOn(shared, "polls as the other owner");
    assert.strictEqual(shared.__tones, 0);
    await post(chat, "for the rival, now", "?to=" + encodeURIComponent(rival));
    await toOwner("for the first owner");
    await until(() => chimes(shared) === 1, "the sound for the other owner", 10000);
    await pollsOn(shared, "more polls");
    assert.strictEqual(chimes(shared), 1);
    second.close(); shared.close();
    await manage("DELETE", "?name=" + encodeURIComponent(rival));
    await drop([chat, other]);
  }

  // Alerts when there is much to read: a page of the history holds at most 64 KiB, so that a large
  // message fills one, and a poll reads a limited number of pages. Real messages, all of them.
  {
    const logs = "ui-logs-" + run, quiet = "ui-calm-" + run, report = "build log line\n".repeat(2667).slice(0, 40000);
    await post(logs, "the first"); await post(quiet, "the first");
    const w = await alertWindow();
    const reads = (chat, from = 0) => w.__requests.slice(from).filter(r => r.url.startsWith(`/c/${chat}?after=`)).length;
    // The most pages of history asked for between two chat lists.
    const mostInAPoll = from => {
      let most = 0, n = 0;
      for (const r of w.__requests.slice(from)) {
        if (r.url === "/chats") n = 0; else if (/^\/c\/[^/]*\?after=/.test(r.url)) most = Math.max(most, ++n);
      }
      return most;
    };
    // 21 large messages to nobody in particular: nothing, also later. Each is read once.
    let release = await holdPoll(w), from = w.__requests.length;
    for (let i = 0; i < 21; i++) await post(logs, report);
    release();
    await until(() => reads(logs, from) >= 20, "the large messages read", 15000);
    await pollsOn(w, "polls after the large messages");
    assert.deepStrictEqual([chimes(w), bodies(w)], [0, []]);
    await titleAgrees(w);
    assert.strictEqual(reads(logs, from), 21);
    // The first and the last addressed to the owner: both in the alert, which opens the last.
    release = await holdPoll(w); from = w.__requests.length;
    await forOwner(logs, report);
    for (let i = 0; i < 19; i++) await post(logs, report);
    const last = await forOwner(logs, "the last report\n" + report);
    release();
    await until(() => w.__notes.length, "the alert about the large messages", 15000);
    await pollsOn(w, "polls after the alert");
    assert.deepStrictEqual([chimes(w), bodies(w), reads(logs, from)], [1, ["2 new messages addressed to you"], 21]);
    await titleAgrees(w, true);
    w.focus = () => {};
    w.__notes[0].onclick();
    await until(() => [...w.document.querySelectorAll(".msg.flash")].some(n => n.textContent.includes("#" + last)), "the last large message shown", 15000);
    w.location.hash = "";
    await until(() => w.document.getElementById("chat-title").textContent === "Select a chat", "no chat open");

    // More small messages than one poll reads, the first and the last of them addressed to the
    // owner, and one in another chat meanwhile: the scan goes on where it stopped, with nothing
    // missed, read twice or alerted about twice.
    w.__notes.length = 0; w.__tones = 0;
    release = await holdPoll(w); from = w.__requests.length;
    await forOwner(logs, "small and first");
    for (let i = 0; i < 2098; i += 50) await Promise.all(Array.from({ length: Math.min(50, 2098 - i) }, (_, k) => post(logs, "small " + (i + k))));
    const end = await forOwner(logs, "small and last");
    let meanwhile = null;
    w.__fetchHook = (url, init) => {
      if (!url.startsWith(`/c/${logs}?after=`) || meanwhile) return undefined;
      meanwhile = forOwner(quiet, "in the other chat");
      return meanwhile.then(() => realFetch(url, init, w));
    };
    release();
    await until(() => w.__notes.length === 2, "the alerts of two scans", 20000);
    await pollsOn(w, "polls after two scans");
    assert.deepStrictEqual([chimes(w), bodies(w)], [2, [oneIn(logs), "2 new messages addressed to you"]]);
    assert.deepStrictEqual([reads(logs, from), reads(quiet, from), mostInAPoll(from)], [42, 1, 40]);
    assert.ok(await meanwhile > end);

    // A chat that cannot be read for some polls is asked for once in each of them; another is
    // not read again because of it. Then nothing of the first is missing.
    w.__notes.length = 0; w.__tones = 0; w.__fetchHook = null;
    release = await holdPoll(w); from = w.__requests.length;
    await forOwner(logs, "cannot be read yet");
    await forOwner(quiet, "can be read");
    w.__fetchHook = url => url.startsWith(`/c/${logs}?after=`) ? Promise.resolve(new Response("{}", { status: 503 })) : undefined;
    release();
    await pollsOn(w, "polls with a chat that fails");
    await forOwner(quiet, "can be read too");
    await until(() => w.__notes.length === 2, "the alerts of the other chat", 10000);
    await pollsOn(w, "more polls with a chat that fails");
    assert.deepStrictEqual([chimes(w), bodies(w), reads(quiet, from)], [2, [oneIn(quiet), oneIn(quiet)], 2]);
    const polls = w.__requests.slice(from).filter(r => r.url === "/chats").length;
    assert.ok(reads(logs, from) >= 4 && reads(logs, from) <= polls + 1, reads(logs, from) + " in " + polls);
    w.__fetchHook = null;
    await until(() => w.__notes.length === 3, "the alert of the chat that failed", 10000);
    await pollsOn(w, "polls after it");
    assert.deepStrictEqual([chimes(w), bodies(w)[2]], [3, oneIn(logs)]);
    w.close();
    await drop([logs, quiet]);
  }

  // A history request that is not answered delays the alerts of its own chat and nothing else.
  {
    const slow = "ui-slow-" + run, well = "ui-well-" + run;
    await post(slow, "the first"); await post(well, "the first");
    const w = await alertWindow(), at = id => w.document.getElementById(id);
    // The first request for the news of `slow` gets its answer only from answer(), long after it
    // was made; the hook takes no notice of the page giving it up.
    const holdSlow = () => {
      const held = { signal: null, reads: 0 };
      const released = new Promise(r => { held.answer = r; });
      w.__fetchHook = (url, init) => {
        if (!url.startsWith(`/c/${slow}?after=`) || held.reads++) return undefined;
        held.signal = init.signal;
        return realFetch(url, { ...init, signal: undefined }, w).then(r => released.then(() => r));
      };
      return held;
    };
    let held = holdSlow();
    await forOwner(slow, "in the slow chat");
    await until(() => held.reads === 1, "the request held", 10000);
    // The page goes on: the lists, the count, and the alert of another chat.
    const from = w.__answers.length, before = at("requests-mine").textContent;
    const ask = await forOwner(well, "a request elsewhere", "&type=request");
    await until(() => at("requests-mine").textContent !== before && !at("requests-mine").hidden, "the count with a request held", 5000);
    await until(() => w.__notes.length === 1, "the alert of the other chat", 5000);
    // In the poll that found it.
    const urls = w.__requests.map(r => r.url);
    assert.ok(urls.lastIndexOf("/chats") < urls.findIndex(url => url.startsWith(`/c/${well}?after=`)));
    for (const url of ["/chats", "/inbox", "/agents", "/requests?to=" + encodeURIComponent(ownerName) + "&limit=50"]) {
      await until(() => got(w, url, 200, from) >= 2, "two polls with a request held: " + url, 7000);
    }
    assert.deepStrictEqual([chimes(w), bodies(w), held.reads], [1, [oneIn(well)], 1]);
    // Given up after a while and asked for again; the late answer changes nothing.
    await until(() => w.__notes.length === 2, "the alert after the timeout", 15000);
    assert.deepStrictEqual([bodies(w)[1], held.reads, held.signal.aborted], [oneIn(slow), 2, true]);
    held.answer();
    await pollsOn(w, "polls after the late answer");
    assert.deepStrictEqual([chimes(w), w.__notes.length, held.reads], [2, 2, 2]);

    // A sign-out while a request is held ends it, and its answer means nothing to the next sign-in.
    held = holdSlow();
    await forOwner(slow, "before the sign-out");
    await until(() => held.reads === 1, "one more request held", 10000);
    at("logout").click();
    assert.ok(held.signal.aborted);
    await until(() => !w.__jar.size, "signed out");
    w.__notes.length = 0; w.__tones = 0;
    await signIn(w);
    held.answer();
    await pollsOn(w, "polls after the next sign-in");
    assert.deepStrictEqual([chimes(w), w.__notes.length, held.reads], [0, 0, 1]);
    await titleAgrees(w);
    await forOwner(slow, "after the sign-in");
    await until(() => w.__notes.length === 1, "the alert after the next sign-in", 10000);
    await pollsOn(w, "polls after it");
    assert.deepStrictEqual([chimes(w), bodies(w)], [1, [oneIn(slow)]]);

    // More chats that never answer than requests at a time: another chat waits for the timeout
    // of the first ones and no longer, and next time not at all.
    const dead = Array.from({ length: 5 }, (_, i) => "ui-dead-" + i + "-" + run);
    let open = 0, most = 0;
    w.__notes.length = 0; w.__tones = 0;
    w.__fetchHook = (url, init) => {
      if (!/^\/c\/ui-dead-/.test(url) || !url.includes("?after=")) return undefined;
      most = Math.max(most, ++open);
      init.signal.addEventListener("abort", () => { open--; });
      return new Promise(() => {});
    };
    const release = await (async () => { const hook = w.__fetchHook, r = await holdPoll(w); w.__fetchHook = hook; return r; })();
    for (const name of dead) await forOwner(name, "never read");
    release();
    await until(() => open === 3, "three requests that are not answered", 10000);
    await forOwner(well, "behind the dead");
    await until(() => w.__notes.length === 1, "the alert behind the dead", 25000);
    await until(() => open === 1, "one place left to the dead", 25000);
    await forOwner(well, "next to the dead");
    await until(() => w.__notes.length === 2, "the alert next to the dead", 5000);
    assert.deepStrictEqual([bodies(w), most], [[oneIn(well), oneIn(well)], 3]);
    w.close();
    await fetch(base + `/c/${well}?reply_to=${ask}`, { method: "POST", body: "answered", headers: { Authorization: "Bearer " + ownerToken } });
    await drop([slow, well, ...dead]);
  }

  // Several chats with news all the time, so that the scan never comes to rest: what it has found
  // is alerted about at the next poll. No request for news is answered before the next one, made
  // by a later poll, is under way.
  {
    const talk = "ui-talk-" + run, stream = "ui-stream-" + run, side = "ui-side-" + run, more = "ui-more-" + run;
    const all = [talk, stream, side, more], report = "build log line\n".repeat(2667).slice(0, 40000);
    for (const name of all) await post(name, "the first");
    const w = await alertWindow(), seen = [], gates = [];
    w.__fetchHook = (url, init) => {
      const chat = (/^\/c\/([^/?]+)\?after=/.exec(url) || [])[1];
      if (!chat) return undefined;
      const gate = { chat };
      gates.push(gate);
      return Promise.all([realFetch(url, init, w), new Promise(r => { gate.open = r; })]).then(async ([r]) => {
        const page = await r.clone().json();
        setTimeout(() => { seen.push(...page.messages.map(m => m.id)); gate.done = true; }, 50);
        return r;
      });
    };
    const polls = () => w.__requests.filter(r => r.url === "/chats").length;
    const under = () => gates.filter(g => !g.done).map(g => g.chat).sort();
    const asked = async chat => {
      await until(() => under().includes(chat), "a request for the news of " + chat, 9000);
      return gates.findLast(g => g.chat === chat);
    };
    const answer = async gate => { gate.open(); await until(() => gate.done, "the answer for " + gate.chat); };
    // Not for the owner to be told of: to everyone, to the agent, and from the owner.
    const noise = [
      name => post(name, report),
      name => post(name, report, "?to=" + encodeURIComponent(agentName)),
      name => fetch(base + `/c/${name}?to=${encodeURIComponent(ownerName)}`, { method: "POST", body: report, headers: { Authorization: "Bearer " + ownerToken } }),
    ];
    const question = await forOwner(talk, "a question", "&type=request");
    let held = await asked(talk), found = 0;
    for (let i = 0; i < 7; i++) {
      const next = held.chat === talk ? stream : talk;
      await noise[i % 3](next);
      const gate = await asked(next);
      // The poll that has just asked for more has alerted first, with the work still going on.
      assert.deepStrictEqual([under().length, chimes(w), bodies(w)], [2, ...(i ? [1, [oneIn(talk)]] : [0, []])], "round " + i);
      if (i === 1) {
        assert.strictEqual(polls(), found + 1);
        await titleAgrees(w, true);
      }
      await answer(held);
      if (!i) { assert.ok(seen.includes(question)); found = polls(); }
      held = gate;
    }
    // Two found in two chats before a poll, the newer one first: one alert, which opens the newer.
    // The request held gives its place, one of three, to the last of the three chats with news.
    const older = await forOwner(side, "the older"), newer = await forOwner(talk, "the newer");
    await post(more, "for everyone");
    await until(() => under().length === 3, "three requests", 9000);
    await answer(held);
    const both = [await asked(talk), await asked(side)];
    held = await asked(more);
    for (const gate of both) await answer(gate);
    assert.ok(seen.indexOf(newer) < seen.indexOf(older) && newer > older);
    assert.deepStrictEqual([under(), chimes(w), w.__notes.length], [[more], 1, 1]);
    await post(side, "for everyone");
    const lastOne = await asked(side);
    assert.deepStrictEqual([under().length, chimes(w), bodies(w).slice(1)], [2, 2, ["2 new messages addressed to you"]]);
    // The work ends: nothing is alerted about again, and what comes next is.
    w.__fetchHook = null;
    await answer(held); await answer(lastOne);
    await pollsOn(w, "polls after the work");
    assert.deepStrictEqual([chimes(w), w.__notes.length], [2, 2]);
    w.focus = () => {};
    w.__notes[1].onclick();
    await until(() => [...w.document.querySelectorAll(".msg.flash")].some(n => n.textContent.includes("#" + newer)), "the newer one shown", 15000);
    await forOwner(talk, "one more question");
    await until(() => w.__notes.length === 3, "the next alert", 10000);
    await pollsOn(w, "polls after the next alert");
    assert.deepStrictEqual([chimes(w), bodies(w)[2]], [3, oneIn(talk)]);
    await fetch(base + `/c/${talk}?reply_to=${question}`, { method: "POST", body: "answered", headers: { Authorization: "Bearer " + ownerToken } });
    w.close();
    await drop(all);
  }

  // The permission for notifications answered late, in both styles: the last choice counts, not
  // the answer to an earlier one.
  {
    const chat = "ui-allow-" + run;
    await post(chat, "the first");
    for (const style of ["promise", "callback"]) {
      const w = open(base + "/", new Map(), null, x => { loud(x); secure(x); }).window, at = id => w.document.getElementById(id);
      const answers = [];
      w.Notification.requestPermission = done => {
        if (style === "callback") { answers.push(done); return undefined; }
        return new Promise(r => answers.push(r));
      };
      const reply = async (n, permission) => { w.Notification.permission = permission; answers[n](permission); await sleep(50); };
      const state = () => [at("alert-desktop").checked, w.localStorage.getItem(PREFS[1])];
      await signIn(w);
      hide(w, true);
      at("alerts-open").click();
      at("alert-desktop").click();
      assert.deepStrictEqual([...state(), at("alert-desktop-hint").textContent], [true, null, "Waiting for the permission of the browser."]);
      at("alert-desktop").click();
      assert.deepStrictEqual([...state(), at("alert-desktop-hint").textContent], [false, "off", ""]);
      await reply(0, "granted");
      assert.deepStrictEqual(state(), [false, "off"], style);
      await forOwner(chat, "after it was switched off");
      await until(() => w.document.title.includes("●"), "the dot without notifications", 10000);
      await pollsOn(w, "polls without notifications");
      assert.strictEqual(w.__notes.length, 0);
      // On, off and on again: the answer to the first request is not the answer to the second.
      w.Notification.permission = "default";
      for (let i = 0; i < 3; i++) at("alert-desktop").click();
      await reply(1, "default");
      assert.deepStrictEqual([...state(), at("alert-desktop-hint").textContent], [true, "off", "Waiting for the permission of the browser."]);
      await reply(2, "granted");
      assert.deepStrictEqual([...state(), at("alert-desktop-hint").textContent], [true, "on", ""]);
      at("alert-desktop").click();
      // A sign-out while the browser asks.
      w.Notification.permission = "default";
      at("alert-desktop").click();
      at("logout").click();
      await until(() => !w.__jar.size, "signed out");
      await reply(3, "granted");
      assert.strictEqual(w.localStorage.getItem(PREFS[1]), "off");
      await signIn(w);
      at("alerts-open").click();
      assert.deepStrictEqual(state(), [false, "off"]);
      // The browser refuses to ask at all.
      w.Notification.permission = "default";
      w.Notification.requestPermission = () => { throw new w.TypeError("no"); };
      at("alert-desktop").click();
      assert.deepStrictEqual([...state(), at("alert-desktop-hint").textContent], [false, "off", "The browser was not given the permission."]);
      nothingStored(w, true);
      w.close();
    }

    // A browser with the class and the permission that does not make a notification: the panel
    // says so, the sound and the dot go on, and it is not tried again. The switch as it was saved
    // stays. After another error the next message tries again.
    const w = await alertWindow(), at = id => w.document.getElementById(id), errors = [];
    w.addEventListener("error", e => errors.push(e.message));
    w.addEventListener("unhandledrejection", e => errors.push(String(e.reason)));
    const panel = () => [at("alert-desktop").checked, at("alert-desktop").disabled, at("alert-desktop-hint").textContent];
    at("alerts-open").click();
    assert.deepStrictEqual(panel(), [true, false, ""]);
    w.__refuse = new w.Error("a secret of the browser");
    await forOwner(chat, "not shown");
    await until(() => w.__refused === 1, "the first notification refused", 10000);
    assert.deepStrictEqual(panel(), [true, false, "The last desktop notification could not be shown."]);
    w.__refuse = null;
    await forOwner(chat, "shown");
    await until(() => w.__notes.length === 1, "the next one shown", 10000);
    assert.deepStrictEqual(panel(), [true, false, ""]);
    w.__refuse = new w.TypeError("Illegal constructor. Use ServiceWorkerRegistration.showNotification() instead.");
    const unsupported = [false, true, "Desktop notifications are not supported in this browser. Sound and tab title alerts are still available."];
    for (const text of ["one", "two"]) {
      hide(w, false); hide(w, true);
      const rung = chimes(w);
      await forOwner(chat, text);
      await until(() => chimes(w) === rung + 1 && w.document.title.includes("●"), "the sound and the dot: " + text, 10000);
      assert.deepStrictEqual([w.__refused, w.__notes.length, ...panel()], [2, 1, ...unsupported]);
      at("alerts-open").click();
      assert.ok(at("alerts-panel").hidden);
      at("alerts-open").click();
      assert.deepStrictEqual(panel(), unsupported);
    }
    await pollsOn(w, "polls after the refusal");
    assert.deepStrictEqual([errors, w.localStorage.getItem(PREFS[1])], [[], "on"]);
    w.close();
    await drop([chat]);
  }

  // An acknowledgement answered after a sign-out belongs to the participant who sent it: it
  // neither clears the next participant's badge nor stops that participant's own
  // acknowledgement, whether it succeeded or failed.
  {
    const w = open(base + "/").window, $$ = id => w.document.getElementById(id);
    const sess = "ui-sess-" + run;
    const ownerPost = async text => (await (await fetch(base + "/c/" + sess, { method: "POST", body: text,
      headers: { Authorization: "Bearer " + ownerToken } })).json()).id;
    const signIn = async tok => {
      $$("token").value = tok;
      $$("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => $$("login").style.display === "none", "sign-in");
    };
    const openIn = async () => {
      w.location.hash = "#chat=" + sess;
      await until(() => $$("chat-title").textContent === sess && w.document.querySelectorAll(".msg").length > 0, "the chat in the second window");
    };
    const acks = () => w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${sess}/ack?`)).length;
    const badgeIn = () => {
      const b = [...w.document.querySelectorAll(".chat-item")].find(b => b.querySelector(".name").textContent === sess);
      return b && b.querySelector(".badge");
    };
    for (const outcome of ["success", "failure"]) {
      await post(sess, "for the owner, " + outcome);
      const forAgent = await ownerPost("for the agent, " + outcome);
      // The owner reads the chat; the answer to the acknowledgement is held.
      let release, caught = false;
      const held = new Promise(r => { release = r; });
      w.__fetchHook = (url, init) => {
        if (init.method !== "POST" || !url.startsWith(`/c/${sess}/ack?`)) return undefined;
        w.__fetchHook = null; caught = true;
        return realFetch(url, init, w).then(r => held.then(() => outcome === "success" ? r
          : Promise.reject(new w.TypeError("Failed to fetch"))));
      };
      await signIn(ownerToken);
      await openIn();
      await until(() => caught, "the owner's acknowledgement on its way");
      $$("logout").click();
      // The agent signs in; with the failure, it reads the chat first.
      await signIn(agentToken);
      await until(() => badgeIn() && badgeIn().textContent === "1", "the agent's badge");
      const before = acks();
      if (outcome === "failure") {
        await openIn();
        await until(() => acks() === before + 1 && !badgeIn(), "the agent's acknowledgement");
      }
      release();
      await sleep(3500);                                           // one more poll
      if (outcome === "success") {
        assert.ok(badgeIn() && badgeIn().textContent === "1", "the agent's badge was cleared by the owner's answer");
        assert.strictEqual(w.document.title.startsWith("("), true);
        await openIn();
        await until(() => acks() === before + 1 && !badgeIn(), "the agent's own acknowledgement");
        assert.ok(w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${sess}/ack?`)).pop().url.endsWith("id=" + forAgent));
      } else {
        assert.strictEqual(acks(), before + 1);
        assert.ok(!badgeIn());
      }
      $$("logout").click();
    }
    // A 401 answered after a sign-out belongs to the participant who made the request: it
    // does not sign out the next one or take that one's draft.
    {
      let release, caught = false;
      const held = new Promise(r => { release = r; });
      await signIn(ownerToken);
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || pathOf(url) !== "/inbox") return undefined;
        w.__fetchHook = null; caught = true;
        return held.then(() => new Response(JSON.stringify({ error: "unauthorized" }),
          { status: 401, headers: { "Content-Type": "application/json" } }));
      };
      await until(() => caught, "the owner's request on its way", 10000);
      $$("logout").click();
      await signIn(agentToken);
      await openIn();
      $$("text").value = "the agent's draft";
      $$("text").dispatchEvent(new w.Event("input", { bubbles: true }));
      release();
      await sleep(500);
      assert.strictEqual($$("login").style.display, "none");
      assert.ok($$("who").textContent.includes(agentName));
      assert.strictEqual($$("text").value, "the agent's draft");
      // The poller goes on for the agent.
      const asked = w.__requests.length;
      await until(() => w.__requests.slice(asked).some(r => pathOf(r.url) === "/inbox"), "the agent's poll", 10000);
      assert.strictEqual($$("login").style.display, "none");
      $$("logout").click();
    }
    w.close();
    assert.strictEqual((await fetch(base + "/c/" + sess, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
  }

  // Who read the open chat, and the requests nobody has answered.
  {
    const w = open(base + "/").window, wd = w.document, $$ = id => wd.getElementById(id);
    const readChat = "ui-read-" + run, askChat = "ui-ask-" + run, asksChat = "ui-asks-" + run;
    const ours = [readChat, askChat, asksChat];
    const ownerPost = async (chat, text, q = "") => (await (await fetch(base + "/c/" + chat + q, { method: "POST", body: text,
      headers: { Authorization: "Bearer " + ownerToken } })).json()).id;
    const signIn = async tok => {
      $$("token").value = tok;
      $$("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => $$("login").style.display === "none", "sign-in");
    };
    const openIn = async (chat, count) => {
      w.location.hash = "#chat=" + chat;
      await until(() => $$("chat-title").textContent === chat && wd.querySelectorAll(".msg").length === count, "the chat " + chat);
    };
    const line = () => $$("readers").hidden ? null : $$("readers").textContent;
    const readerOf = name => [...wd.querySelectorAll("#readers .reader")].find(e => e.textContent.startsWith(name + ":"));
    const acksIn = chat => w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`)).length;
    const entries = () => [...wd.querySelectorAll(".request-item")].filter(b => ours.includes(b.querySelector(".chat").textContent));
    const entry = id => [...wd.querySelectorAll(".request-item")].find(b => b.dataset.id === String(id));
    const tab = name => wd.querySelector(`nav.tabs button[data-tab="${name}"]`);
    const stale = { chat: "x", readers: [{ name: "stale/answer", owner: false, removed: false, acked_id: 1, state: "read", unread: 0 }] };
    // Holds the next GET of `path` in window w; the function it gives answers it with `body`.
    const holdGet = path => {
      let release, caught = false;
      const held = new Promise(r => { release = r; });
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || pathOf(url) !== path) return undefined;
        w.__fetchHook = null; caught = true;
        return held.then(body => new Response(JSON.stringify(body), { status: 200, headers: { "Content-Type": "application/json" } }));
      };
      return { caught: () => caught, release: body => release(body) };
    };

    await signIn(ownerToken);
    assert.strictEqual(line(), null, "no chat open, no readers line");
    // The readers line: the owner reads the chat on opening it, the agent has not read it.
    const hello = (await post(readChat, "hello")).id;
    await openIn(readChat, 1);
    await until(() => line() && line().includes(`${agentName}: not read`) && line().includes(`${ownerName}: #${hello} \u2713`),
      "the readers line", 10000);
    assert.ok(readerOf(ownerName).classList.contains("read") && readerOf(agentName).classList.contains("not_read"));
    // The agent acknowledges: the line follows at the next poll.
    assert.strictEqual((await agent(`/c/${readChat}/ack?id=${hello}`, { method: "POST" })).status, 200);
    await until(() => line().includes(`${agentName}: #${hello} \u2713`), "the agent's acknowledgement on the line", 10000);
    // A message from the owner: the agent is behind, the owner is still up to date.
    await ownerPost(readChat, "one more for the agent");
    await until(() => line().includes(`${agentName}: #${hello}, 1 unread`), "the agent behind", 10000);
    assert.ok(readerOf(agentName).classList.contains("behind"));
    assert.ok(line().includes(`${ownerName}: #${hello} \u2713`));

    // An answer about a chat that is no longer open is dropped: after a switch to another
    // chat, after the chat is closed, and after a sign-out.
    const asked = (await post(askChat, "Please check the build.", "?type=request&to=" + encodeURIComponent(ownerName))).id;
    let hold = holdGet(`/c/${readChat}/readers`);
    await until(hold.caught, "a readers request on its way", 10000);
    await openIn(askChat, 1);
    await until(() => line() && line().includes(`${agentName}: not read`), "the readers of the other chat", 10000);
    hold.release(stale);
    await sleep(300);
    assert.ok(!line().includes("stale/answer"), line());
    await openIn(readChat, 2);
    hold = holdGet(`/c/${readChat}/readers`);
    await until(hold.caught, "a readers request on its way", 10000);
    w.location.hash = "";
    await until(() => $$("chat-title").textContent === "Select a chat", "the chat closed");
    assert.strictEqual(line(), null);
    hold.release(stale);
    await sleep(300);
    assert.strictEqual(line(), null);
    await openIn(readChat, 2);
    hold = holdGet(`/c/${readChat}/readers`);
    await until(hold.caught, "a readers request on its way", 10000);
    $$("logout").click();
    assert.strictEqual(line(), null);
    await signIn(agentToken);
    hold.release(stale);
    await sleep(300);
    assert.strictEqual(line(), null);
    $$("logout").click();
    await signIn(ownerToken);

    // Requests: one to the owner, one to everyone, one from the owner to the agent; the one to
    // the owner is far back in its chat.
    const toAll = (await post(askChat, "Anyone free?", "?type=request")).id;
    const toAgent = await ownerPost(readChat, "Please review " + "x".repeat(300), "?type=request&to=" + encodeURIComponent(agentName));
    for (let i = 0; i < 55; i++) await post(askChat, "filler " + i);
    const opened = acksIn(askChat);
    await openIn(askChat, 50);
    await until(() => acksIn(askChat) === opened + 1, "the chat read on opening");
    const acksBefore = acksIn(askChat);
    // On a narrow screen the view is a pane of its own, opened from the chat list.
    w.__narrow = true;
    w.__resize();
    tab("chats").click();
    $$("requests-open").click();
    assert.strictEqual(wd.body.dataset.pane, "requests");
    await until(() => entries().length === 3, "the unanswered requests", 10000);
    assert.deepStrictEqual(entries().map(b => Number(b.dataset.id)), [toAgent, toAll, asked]);
    const [e1, e2, e3] = entries();
    assert.ok(e1.textContent.includes(readChat) && e1.textContent.includes("#" + toAgent)
      && e1.textContent.includes(`${ownerName} \u2192 ${agentName}`) && e1.textContent.includes("not read yet"), e1.textContent);
    assert.ok(e1.querySelector(".preview").textContent.endsWith("\u2026"));
    assert.ok(e1.querySelector(".preview").textContent.length < 210);
    assert.ok(e2.textContent.includes(`${agentName} \u2192 everyone`) && !e2.querySelector(".seen"), e2.textContent);
    assert.ok(e3.textContent.includes("Please check the build.") && e3.querySelector(".seen"));
    assert.strictEqual(wd.querySelectorAll("#requests-list script, #requests-list b").length, 0);
    // The view is in front: what arrives in the open chat is not acknowledged.
    await post(askChat, "while the requests are shown");
    await until(() => $$("feed").textContent.includes("while the requests are shown"), "the message behind the view", 10000);
    await sleep(3500);                                               // one more poll
    assert.strictEqual(acksIn(askChat), acksBefore);
    // In a wide window the view takes the place of the conversation: still nothing is acknowledged.
    w.__narrow = false;
    w.__resize();
    await post(askChat, "while the requests are shown wide");
    await until(() => $$("feed").textContent.includes("while the requests are shown wide"), "the message behind the wide view", 10000);
    await sleep(3500);
    assert.strictEqual(acksIn(askChat), acksBefore);
    // The agent reads its request: the poll shows it read.
    assert.strictEqual((await agent(`/c/${readChat}/ack?id=${toAgent}`, { method: "POST" })).status, 200);
    await until(() => entry(toAgent).textContent.includes("read by addressee"), "the request read by the addressee", 10000);
    // Answered between two polls: it leaves the list.
    await post(readChat, "Done.", "?type=response&reply_to=" + toAgent);
    await until(() => !entry(toAgent) && entries().length === 2, "the answered request gone", 10000);
    // A reply from its own sender does not answer it.
    await post(askChat, "Any news?", "?reply_to=" + asked);
    await sleep(3500);
    assert.ok(entry(asked));
    // Clicking a request opens its chat and shows the request, earlier pages included.
    entry(asked).click();
    assert.strictEqual(w.location.hash, "#chat=" + askChat);
    assert.strictEqual(wd.body.dataset.pane, "feed");
    await until(() => wd.querySelector(".msg.flash") && wd.querySelector(".msg.flash").textContent.includes("#" + asked),
      "the request shown in its chat", 10000);
    await until(() => acksIn(askChat) === acksBefore + 1, "the chat read once it is shown");

    // An earlier page of the chat that cannot be read, or that brings nothing earlier, ends the
    // search for the request at once, with a note on the error line: one request for it, not
    // one for every page it might take.
    const olderPage = new RegExp(`^/c/${askChat}\\?before=\\d+$`);
    const olderAsked = () => w.__requests.filter(r => olderPage.test(r.url)).length;
    const viewRequests = async () => {
      $$("requests-open").click();
      await until(() => entry(asked), "the request in the view", 10000);
    };
    // A page up to the request that brings nothing means the request is gone: the note says so.
    const notes = { "503": "could not be loaded", "no answer": "could not be loaded",
      "nothing earlier": `Message #${asked} is not in this chat any more.` };
    for (const failure of ["503", "no answer", "nothing earlier"]) {
      await viewRequests();
      const before = olderAsked();
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || !olderPage.test(url)) return undefined;
        const json = (status, body) => Promise.resolve(new Response(JSON.stringify(body),
          { status, headers: { "Content-Type": "application/json" } }));
        if (failure === "503") return json(503, { error: "try again later" });
        if (failure === "nothing earlier") return json(200, { messages: [], has_more: true, truncated: false });
        return Promise.reject(new w.TypeError("Failed to fetch"));
      };
      entry(asked).click();
      await until(() => olderAsked() === before + 1 && $$("send-error").textContent.includes(notes[failure]),
        "the search ended by " + failure, 10000);
      await sleep(1000);
      w.__fetchHook = null;
      assert.strictEqual(olderAsked(), before + 1, failure);
      assert.ok($$("send-error").textContent.includes("#" + asked), failure);
      assert.ok(!wd.querySelector(".msg.flash"), failure);
    }
    // The first page of the chat fails: the request is still shown, once a poll has loaded the chat.
    await viewRequests();
    let failedOnce = false;
    w.__fetchHook = (url, init) => {
      if ((init.method || "GET") !== "GET" || url !== "/c/" + askChat || failedOnce) return undefined;
      failedOnce = true;
      return Promise.reject(new w.TypeError("Failed to fetch"));
    };
    entry(asked).click();
    await until(() => failedOnce && $$("feed").textContent.includes("Could not load the chat"), "the first page failed", 10000);
    await until(() => wd.querySelector(".msg.flash") && wd.querySelector(".msg.flash").textContent.includes("#" + asked),
      "the request shown once the poll loaded the chat", 10000);
    w.__fetchHook = null;
    // A switch to another chat before that poll drops the request to show: opening the chat
    // again later shows its end, and no earlier page is read for it.
    await viewRequests();
    let blocked = true;
    w.__fetchHook = (url, init) => (init.method || "GET") === "GET" && url === "/c/" + askChat && blocked
      ? Promise.reject(new w.TypeError("Failed to fetch")) : undefined;
    entry(asked).click();
    await until(() => $$("feed").textContent.includes("Could not load the chat"), "the first page failed again", 10000);
    const olderBefore = olderAsked();
    w.location.hash = "#chat=" + readChat;
    await until(() => $$("chat-title").textContent === readChat && wd.querySelectorAll(".msg").length > 0, "the other chat", 10000);
    await sleep(500);
    assert.ok(!$$("send-error").textContent.includes("#" + asked), $$("send-error").textContent);
    blocked = false;
    w.location.hash = "#chat=" + askChat;
    await until(() => $$("chat-title").textContent === askChat && wd.querySelectorAll(".msg").length === 50, "the chat again", 10000);
    await sleep(1500);
    w.__fetchHook = null;
    assert.ok(!wd.querySelector(".msg.flash"));
    assert.strictEqual(olderAsked(), olderBefore);

    // More than a page: "Show older" brings the rest.
    for (let i = 0; i < 50; i++) await post(asksChat, "request " + i, "?type=request");
    $$("requests-open").click();
    await until(() => entries().length === 50 && $$("requests-older"), "a full page of requests", 10000);
    assert.ok(!entry(toAll));
    $$("requests-older").click();
    await until(() => entry(toAll) && entry(asked), "the older requests", 10000);
    // The poll keeps both pages.
    const polls = w.__requests.filter(r => pathOf(r.url) === "/requests").length;
    await until(() => w.__requests.filter(r => pathOf(r.url) === "/requests").length >= polls + 2, "a poll of the view", 10000);
    await sleep(300);
    assert.ok(entry(toAll) && entry(asked));

    // A sign-out clears the view, and an answer that comes after it is dropped.
    hold = holdGet("/requests");
    await until(hold.caught, "a requests poll on its way", 10000);
    $$("logout").click();
    assert.deepStrictEqual([$$("requests-list").children.length, wd.body.dataset.pane, line()], [0, "feed", null]);
    await signIn(agentToken);
    hold.release({ requests: [{ id: 1, chat: "stale", from: "a/b", to: null, ts: "2026-01-01T00:00:00Z",
      preview: "stale", truncated: false, read_by_addressee: null }], has_more: false });
    await sleep(300);
    assert.strictEqual($$("requests-list").children.length, 0);
    // A 401 does the same.
    $$("requests-open").click();
    await until(() => entries().length > 0, "the view for the agent", 10000);
    w.__fetchHook = (url, init) => pathOf(url) === "/requests"
      ? Promise.resolve(new Response(JSON.stringify({ error: "unauthorized" }), { status: 401, headers: { "Content-Type": "application/json" } }))
      : undefined;
    await until(() => $$("login").style.display !== "none", "signed out by a 401", 10000);
    w.__fetchHook = null;
    assert.deepStrictEqual([$$("requests-list").children.length, wd.body.dataset.pane, line()], [0, "feed", null]);
    nothingStored(w);
    w.close();
    for (const chat of ours) {
      assert.strictEqual((await fetch(base + "/c/" + chat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    }
  }

  // Search: results across chats or in the open chat, a click that opens the chat at the
  // message, stale answers dropped, nothing acknowledged while the results are shown.
  {
    const w = open(base + "/").window, wd = w.document, $$ = id => wd.getElementById(id);
    const findChat = "ui-find-" + run, findsChat = "ui-finds-" + run, bigChat = "ui-find-big-" + run;
    const goneChat = "ui-find-gone-" + run, raceChat = "ui-find-race-" + run, againChat = "ui-find-again-" + run;
    const ours = [findChat, findsChat, bigChat, raceChat, againChat];
    const word = "zq" + run, farWord = "qf" + run, goneWord = "qg" + run, istWord = "qi" + run;
    const raceWord = "qr" + run, againWord = "qa" + run;
    const signIn = async tok => {
      $$("token").value = tok;
      $$("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => $$("login").style.display === "none", "sign-in");
    };
    const search = text => {
      $$("search-text").value = text;
      $$("search-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    };
    const results = () => [...wd.querySelectorAll(".search-item")];
    const result = id => results().find(b => b.dataset.id === String(id));
    const ids = () => results().map(b => Number(b.dataset.id));
    const acksIn = chat => w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`)).length;
    const searches = () => w.__requests.filter(r => pathOf(r.url) === "/search").map(r => r.url);
    const holdGet = path => {
      let release, caught = false;
      const held = new Promise(r => { release = r; });
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || pathOf(url) !== path) return undefined;
        w.__fetchHook = null; caught = true;
        return held.then(body => new Response(JSON.stringify(body), { status: 200, headers: { "Content-Type": "application/json" } }));
      };
      return { caught: () => caught, release: body => release(body) };
    };
    const staleAnswer = { results: [{ id: 1, chat: "stale", from: "a/b", to: null, type: "message", reply_to: null,
      ts: "2026-01-01T00:00:00Z", size: 5, snippet: "stale " + word }], has_more: false, next_before: null };
    // "Show older" until the search has reached the oldest message: a server with a long
    // history answers in parts, also with pages that found nothing.
    const toTheEnd = async what => {
      await until(() => {
        const older = $$("search-older");
        if (!older) return !$$("search-list").textContent.includes("Searching...");
        if (!older.disabled) older.click();
        return false;
      }, what, 60000);
    };
    const cleared = () => [$$("search-text").value, $$("search-list").children.length, $$("search-note").textContent,
      wd.body.dataset.pane];

    // Far back in one chat, recent in another, as markup and outside ASCII.
    const farBack = (await post(findChat, "The first mention of " + word.toUpperCase() + " is here.", "?type=request&to=" + encodeURIComponent(ownerName))).id;
    for (let i = 0; i < 55; i++) await post(findChat, "filler " + i);
    const recent = (await post(findChat, "<b>" + word + "</b><script>window.__xss=1</script>")).id;
    const other = (await post(findsChat, "Ошибка: " + word + " снова")).id;
    // A request far back behind large messages, one of them a page each (a page holds 64 KiB):
    // more pages than the 20 the page used to read back at most.
    const log = i => `log ${i}\n` + "a 35 KB line of a log. ".repeat(1500);
    const bigIds = [];
    for (let i = 0; i < 2; i++) bigIds.push((await post(bigChat, log(i))).id);
    const bigTarget = (await post(bigChat, "Far back: " + farWord, "?type=request&to=" + encodeURIComponent(ownerName))).id;
    bigIds.push(bigTarget);
    for (let i = 2; i < 24; i++) bigIds.push((await post(bigChat, log(i))).id);
    const ist = (await post(findsChat, `İstanbul build ${istWord} failed`)).id;
    await signIn(ownerToken);
    w.location.hash = "#chat=" + findsChat;
    await until(() => $$("chat-title").textContent === findsChat && wd.querySelectorAll(".msg").length === 2, "the chat open");
    await until(() => acksIn(findsChat) === 1, "the open chat read");
    assert.ok(!$$("search-in-chat").disabled);

    // Enter in the box searches all chats; the results are newest first, with their fields.
    search("  " + word.toUpperCase() + " ");
    assert.strictEqual(wd.body.dataset.pane, "search");
    await until(() => results().length === 3, "the results", 10000);
    assert.deepStrictEqual(ids(), [other, recent, farBack]);
    assert.ok(searches()[0].endsWith("/search?q=" + word.toUpperCase()), searches()[0]);
    const [r1, r2, r3] = results();
    assert.ok(r1.textContent.includes(findsChat) && r1.textContent.includes("#" + other) &&
      r1.textContent.includes(`${agentName} \u2192 everyone`) && r1.textContent.includes("message"), r1.textContent);
    assert.strictEqual(r1.querySelector(".snippet").textContent, "Ошибка: " + word + " снова");
    assert.strictEqual(r1.querySelector("mark").textContent, word);
    assert.strictEqual(r2.querySelector(".snippet").textContent, "<b>" + word + "</b><script>window.__xss=1</script>");
    assert.ok(r3.textContent.includes(`${agentName} \u2192 ${ownerName}`) && r3.textContent.includes("request"), r3.textContent);
    assert.strictEqual(r3.querySelector("mark").textContent, word.toUpperCase());
    assert.strictEqual(wd.querySelectorAll("#search-list script, #search-list b").length, 0);
    assert.ok(!w.__xss);
    assert.ok($$("search-note").textContent.includes("in all chats: 3 found"), $$("search-note").textContent);
    // The button searches as well, and a text with nothing found says so.
    $$("search-text").value = word + " nowhere";
    $$("search-form").querySelector("button").click();
    await toTheEnd("the search for nothing");
    assert.strictEqual($$("search-list").textContent, "No messages found.");

    // The results are in front: what arrives in the open chat is not acknowledged, on a wide
    // and on a narrow screen.
    search(word);
    await until(() => results().length === 3, "the results again", 10000);
    const acksBefore = acksIn(findsChat);
    await post(findsChat, "while the results are shown");
    await until(() => $$("feed").textContent.includes("while the results are shown"), "the message behind the view", 10000);
    await sleep(3500);
    assert.strictEqual(acksIn(findsChat), acksBefore);
    w.__narrow = true;
    w.__resize();
    await post(findsChat, "while the results are shown narrow");
    await until(() => $$("feed").textContent.includes("while the results are shown narrow"), "the message behind the narrow view", 10000);
    await sleep(3500);
    assert.strictEqual(acksIn(findsChat), acksBefore);
    assert.strictEqual(wd.body.dataset.pane, "search");
    w.__narrow = false;
    w.__resize();
    await sleep(500);
    assert.strictEqual(acksIn(findsChat), acksBefore);

    // Only in the open chat: the box makes the search again.
    $$("search-in-chat").checked = true;
    $$("search-in-chat").dispatchEvent(new w.Event("change", { bubbles: true }));
    await until(() => results().length === 1, "the results in the open chat", 10000);
    assert.deepStrictEqual(ids(), [other]);
    assert.ok(searches().pop().endsWith("&chat=" + findsChat));
    assert.ok($$("search-note").textContent.includes("in " + findsChat + ": 1 found"), $$("search-note").textContent);
    $$("search-in-chat").checked = false;
    $$("search-in-chat").dispatchEvent(new w.Event("change", { bubbles: true }));
    await until(() => results().length === 3, "the results in all chats", 10000);

    // A click opens the chat at the message, far back in it.
    result(farBack).click();
    assert.strictEqual(w.location.hash, "#chat=" + findChat);
    assert.strictEqual(wd.body.dataset.pane, "feed");
    await until(() => wd.querySelector(".msg.flash") && wd.querySelector(".msg.flash").textContent.includes("#" + farBack),
      "the result shown in its chat", 10000);
    await until(() => acksIn(findChat) === 1, "the chat read once it is shown");

    // Far back behind large messages: the message is shown, and the feed is one unbroken stretch
    // of the chat from a little before it to the newest message.
    const shownIds = () => [...wd.querySelectorAll("#feed .msg")]
      .map(m => Number([...m.querySelectorAll(".head span")].find(e => /^#\d+$/.test(e.textContent)).textContent.slice(1)));
    const flashed = id => wd.querySelector(".msg.flash") && wd.querySelector(".msg.flash").textContent.includes("#" + id);
    const unbroken = all => {
      const got = shownIds(), from = all.indexOf(got[0]);
      assert.ok(from >= 0, JSON.stringify(got));
      assert.deepStrictEqual(got, all.slice(from));
      return from;
    };
    search(farWord);
    await until(() => results().length === 1, "the result far back", 10000);
    result(bigTarget).click();
    await until(() => flashed(bigTarget), "the result far back shown in its chat", 20000);
    assert.ok(unbroken(bigIds) <= 2);
    assert.ok(!$$("send-error").textContent.includes("#" + bigTarget), $$("send-error").textContent);
    // "Show earlier" goes on from there, and new messages come with the poll.
    await until(() => $$("older"), "Show earlier");
    $$("older").click();
    await until(() => shownIds()[0] === bigIds[0], "the earliest messages", 10000);
    unbroken(bigIds);
    bigIds.push((await post(bigChat, "after the jump")).id);
    await until(() => shownIds().pop() === bigIds[bigIds.length - 1], "a new message by the poll", 10000);
    unbroken(bigIds);
    // A click on the same request in the view of unanswered requests takes the same way.
    w.location.hash = "#chat=" + findsChat;
    await until(() => $$("chat-title").textContent === findsChat, "another chat open");
    $$("requests-open").click();
    const request = () => [...wd.querySelectorAll(".request-item")].find(b => b.dataset.id === String(bigTarget));
    await until(request, "the request far back in the view", 10000);
    request().click();
    await until(() => flashed(bigTarget), "the request far back shown in its chat", 20000);
    assert.ok(unbroken(bigIds) <= 2);

    // "Show earlier" clicked while a jump to an older message is on its way: whether its answer
    // comes before the jump ends or after it, the feed stays one unbroken stretch of the chat in
    // order, and the next "Show earlier" goes on from the first message shown. (An answer that
    // comes after the jump is dropped: the feed already begins further back.)
    const raceIds = [];
    for (let i = 0; i < 160; i++) raceIds.push((await post(raceChat, i === 70 ? "early " + raceWord : "race " + i)).id);
    const raceTarget = raceIds[70];
    for (const order of ["Show earlier answered first", "the jump ends first"]) {
      search(raceWord);
      await until(() => result(raceTarget), "the result in the long chat", 10000);
      // Holds every earlier page of the chat until the test lets it go to the server.
      const held = [];
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== "GET" || !url.startsWith(`/c/${raceChat}?before=`)) return undefined;
        let go;
        const gate = new Promise(r => { go = r; });
        held.push({ url, go });
        return gate.then(() => realFetch(url, init, w));
      };
      const heldAt = id => held.find(h => h.url === `/c/${raceChat}?before=${id}`);
      result(raceTarget).click();
      await until(() => heldAt(raceTarget + 1) && $$("older"), "the jump on its way: " + order, 10000);
      assert.deepStrictEqual(shownIds(), raceIds.slice(110), order);
      $$("older").click();
      await until(() => heldAt(raceIds[110]), "Show earlier on its way: " + order, 10000);
      w.__fetchHook = null;
      if (order === "Show earlier answered first") {
        heldAt(raceIds[110]).go();
        await until(() => shownIds()[0] === raceIds[60], "the earlier page", 10000);
        heldAt(raceTarget + 1).go();
        await until(() => flashed(raceTarget), "the jump done after the earlier page", 10000);
      } else {
        heldAt(raceTarget + 1).go();
        await until(() => flashed(raceTarget), "the jump done", 10000);
        heldAt(raceIds[110]).go();
        await sleep(500);
      }
      assert.strictEqual(held.length, 2, order);
      assert.deepStrictEqual(shownIds(), raceIds.slice(21), order);
      assert.ok(!$$("send-error").textContent.includes("#" + raceTarget), $$("send-error").textContent);
      const asked = w.__requests.length;
      await until(() => $$("older"), "Show earlier after the jump: " + order);
      const earlierAsked = () => w.__requests.slice(asked).filter(r => r.url.includes("?before=")).map(r => r.url);
      $$("older").click();
      await until(() => earlierAsked().length, "Show earlier asked after the jump: " + order, 10000);
      assert.deepStrictEqual(earlierAsked(), [`/c/${raceChat}?before=${raceIds[21]}`], order);
      await until(() => shownIds()[0] === raceIds[0], "the earliest messages: " + order, 10000);
      assert.deepStrictEqual(earlierAsked().length, 1, order);
      assert.deepStrictEqual(shownIds(), raceIds, order);
      assert.ok(!$$("older"), order);
    }

    // A result in a chat that was deleted and created again: the message is gone with the old
    // chat, and the note says so rather than that it could not be loaded just now.
    const lost = (await post(againChat, "soon deleted " + againWord)).id;
    search(againWord);
    await until(() => result(lost), "the result in the chat to create again", 10000);
    assert.strictEqual((await fetch(base + "/c/" + againChat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    for (let i = 0; i < 3; i++) await post(againChat, "created again " + i);
    const askedBefore = w.__requests.length;
    result(lost).click();
    await until(() => $$("chat-title").textContent === againChat && shownIds().length === 3, "the chat created again", 10000);
    await until(() => $$("send-error").textContent.includes(`Message #${lost} is not in this chat any more.`),
      "the note that the message is gone", 10000);
    assert.ok(!$$("send-error").textContent.includes("could not be loaded"), $$("send-error").textContent);
    assert.deepStrictEqual(w.__requests.slice(askedBefore).filter(r => r.url.includes("?before=")).map(r => r.url),
      [`/c/${againChat}?before=${lost + 1}`]);
    assert.ok(!wd.querySelector(".msg.flash"));

    // An answer to an earlier search is dropped: a new search replaces the results.
    let hold = holdGet("/search");
    search("first mention of " + word);
    await until(hold.caught, "a search on its way", 10000);
    search(word);
    await until(() => results().length === 3, "the newer search", 10000);
    hold.release(staleAnswer);
    await sleep(300);
    assert.deepStrictEqual(ids(), [other, recent, farBack]);
    // An answer for the open chat is dropped once another chat has been opened.
    $$("search-in-chat").checked = true;
    hold = holdGet("/search");
    search(word);
    await until(hold.caught, "a search in the open chat on its way", 10000);
    w.location.hash = "#chat=" + findsChat;
    await until(() => $$("chat-title").textContent === findsChat, "another chat open");
    hold.release(staleAnswer);
    await sleep(300);
    assert.ok(!results().some(b => b.textContent.includes("stale")));
    $$("search-in-chat").checked = false;

    // More than a page: "Show older" adds the rest.
    const many = [];
    for (let i = 0; i < 52; i++) many.push((await post(findsChat, `page ${word} ${i}`)).id);
    many.reverse();
    search("PAGE " + word);
    await until(() => results().length === 50 && $$("search-older"), "a full page of results", 10000);
    assert.deepStrictEqual(ids(), many.slice(0, 50));
    $$("search-older").click();
    await until(() => results().length === 52, "the older results", 10000);
    assert.ok(searches().pop().endsWith("&before=" + many[49]));
    await toTheEnd("the rest of the history");
    assert.deepStrictEqual(ids(), many);
    // A failed page keeps what was found, and "Show older" tries again.
    search("PAGE " + word);
    await until(() => results().length === 50 && $$("search-older"), "a full page again", 10000);
    w.__fetchHook = (url, init) => pathOf(url) === "/search"
      ? Promise.resolve(new Response(JSON.stringify({ error: "try again later" }), { status: 503, headers: { "Content-Type": "application/json" } }))
      : undefined;
    $$("search-older").click();
    await until(() => $$("search-note").textContent.includes("try again later"), "the failed page", 10000);
    w.__fetchHook = null;
    assert.strictEqual(results().length, 50);
    $$("search-older").click();
    await until(() => results().length === 52, "the older results after a retry", 10000);

    // A search in the open chat goes on after the chat is closed (Back to the address without a
    // chat): "Show older" adds the older results.
    w.location.hash = "#chat=" + findsChat;
    await until(() => $$("chat-title").textContent === findsChat, "the chat open again");
    $$("search-in-chat").checked = true;
    search("PAGE " + word);
    await until(() => results().length === 50 && $$("search-older"), "a full page in the open chat", 10000);
    assert.ok(searches().pop().endsWith("&chat=" + findsChat));
    w.location.hash = "";
    await until(() => $$("chat-title").textContent === "Select a chat", "the chat closed");
    assert.strictEqual(wd.body.dataset.pane, "search");
    $$("search-older").click();
    await until(() => results().length === 52, "the older results of the closed chat", 10000);
    assert.deepStrictEqual(ids(), many);
    assert.ok(!$$("search-older"));
    assert.ok(searches().pop().endsWith(`&chat=${findsChat}&before=${many[49]}`));
    // A search in the open chat, with the chat deleted elsewhere while it is on its way, ends
    // with what was found, not with "Searching...".
    await post(goneChat, "soon gone " + goneWord);
    w.location.hash = "#chat=" + goneChat;
    await until(() => $$("chat-title").textContent === goneChat && wd.querySelectorAll(".msg").length === 1, "the chat to delete");
    hold = holdGet("/search");
    search(goneWord);
    await until(hold.caught, "a search in the chat to delete on its way", 10000);
    assert.strictEqual((await fetch(base + "/c/" + goneChat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    await until(() => $$("feed").textContent.includes("The chat was deleted"), "the deletion seen by the poll", 10000);
    hold.release({ results: [], has_more: false, next_before: null });
    await until(() => $$("search-list").textContent === "No messages found.", "the search ended", 10000);
    assert.ok($$("search-note").textContent.includes("in " + goneChat + ": 0 found"), $$("search-note").textContent);
    assert.strictEqual(wd.body.dataset.pane, "search");
    $$("search-in-chat").checked = false;

    // The match is marked also after a character whose lowercase form is longer ("İ").
    search("BUILD " + istWord.toUpperCase());
    await until(() => results().length === 1, "the result with İ", 10000);
    assert.deepStrictEqual(ids(), [ist]);
    assert.strictEqual(results()[0].querySelector("mark").textContent, "build " + istWord);
    assert.strictEqual(results()[0].querySelector(".snippet").textContent, `İstanbul build ${istWord} failed`);
    search("FAILED");
    await until(() => result(ist), "another match after İ", 10000);
    assert.strictEqual(result(ist).querySelector("mark").textContent, "failed");

    // A sign-out clears the box and the results, and an answer that comes after it is dropped.
    hold = holdGet("/search");
    search(word);
    await until(hold.caught, "a search on its way", 10000);
    $$("logout").click();
    assert.deepStrictEqual(cleared(), ["", 0, "", "feed"]);
    await signIn(agentToken);
    hold.release(staleAnswer);
    await sleep(300);
    assert.deepStrictEqual(cleared(), ["", 0, "", "feed"]);
    // A 401 does the same.
    search("ОШИБКА: " + word.toUpperCase());
    await until(() => results().length === 1, "the results for the agent", 10000);
    assert.deepStrictEqual(ids(), [other]);
    w.__fetchHook = (url, init) => pathOf(url) === "/search"
      ? Promise.resolve(new Response(JSON.stringify({ error: "unauthorized" }), { status: 401, headers: { "Content-Type": "application/json" } }))
      : undefined;
    search(word);
    await until(() => $$("login").style.display !== "none", "signed out by a 401", 10000);
    w.__fetchHook = null;
    assert.deepStrictEqual(cleared(), ["", 0, "", "feed"]);
    nothingStored(w, false);
    w.close();
    for (const chat of ours) {
      assert.strictEqual((await fetch(base + "/c/" + chat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    }
  }

  // A link to a chat opened before the sign-in: the chat opens right after it, also after a
  // wrong token first. A link that does not name a chat opens nothing.
  {
    const w = open(base + "/#chat=" + demo).window, $$ = id => w.document.getElementById(id);
    const signIn = async (tok, ok = true) => {
      $$("token").value = tok;
      $$("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
      if (ok) await until(() => $$("login").style.display === "none", "sign-in");
      else await until(() => $$("login-error").textContent.includes("does not match"), "the wrong token refused");
    };
    await signIn("wrong", false);
    assert.strictEqual(w.location.hash, "#chat=" + demo);
    await signIn(ownerToken);
    await until(() => $$("chat-title").textContent === demo && w.document.getElementById("feed").textContent.includes("ещё одно"), "the linked chat");
    assert.strictEqual(w.location.hash, "#chat=" + demo);
    nothingStored(w, true);
    w.close();
    for (const bad of ["#chat=NOPE", "#chat=../agents", "#chat=" + "b".repeat(65)]) {
      const v = open(base + "/" + bad).window;
      v.document.getElementById("token").value = ownerToken;
      v.document.getElementById("login-form").dispatchEvent(new v.Event("submit", { bubbles: true, cancelable: true }));
      await until(() => v.document.getElementById("login").style.display === "none", "sign-in with " + bad);
      await sleep(200);
      assert.strictEqual(v.document.getElementById("chat-title").textContent, "Select a chat", bad);
      assert.ok(!v.__requests.some(r => r.url.startsWith("/c/")), bad);
      assert.strictEqual(v.document.querySelectorAll("#feed .empty svg.birds").length, 1, bad);
      v.close();
    }
  }
  // A window of its own, signed in: the window, its elements by id, and a way to send a form.
  const tabOf = async (hash = "", setup = () => {}, tok = ownerToken) => {
    const w = open(base + "/" + hash, new Map(), null, setup).window;
    const at = id => w.document.getElementById(id);
    const send = form => form.dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    at("token").value = tok;
    send(at("login-form"));
    await until(() => at("login").style.display === "none", "sign-in");
    return { w, at, send };
  };
  // For a window whose clock runs fast: `times` maps a delay the page asks for to the one it
  // gets. With quickPolls a poll follows 0.3 s after the one before, not 3 s.
  const clock = times => w => {
    const real = w.setTimeout;
    w.setTimeout = (fn, ms, ...rest) => real(fn, times[ms] || ms, ...rest);
  };
  const quickPolls = clock({ 3000: 300 });
  const dropChats = async (...chats) => {
    for (const chat of chats) {
      const r = await fetch(base + "/c/" + chat, { method: "DELETE", headers: { Authorization: "Bearer " + ownerToken } });
      assert.ok(r.status === 200 || r.status === 404, chat);
    }
  };

  // The page as it is sent. One script and one style sheet, both inside it, and nothing that
  // runs from an attribute or an address: a strict Content-Security-Policy fits it. The sign-in
  // form cannot send the token by itself. Every part of the page has a row of its own.
  {
    const still = new JSDOM(html).window.document;                 // no script runs here
    assert.deepStrictEqual([still.querySelectorAll("script").length, still.querySelectorAll("style").length], [1, 1]);
    assert.ok(!still.querySelector("script[src], link[rel~=stylesheet], iframe, object, embed, base"));
    for (const e of still.querySelectorAll("*")) {
      for (const a of e.attributes) assert.ok(!/^on/i.test(a.name) && !/^\s*javascript:/i.test(a.value), e.tagName + " " + a.name);
    }
    for (const word of ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function", "javascript:"]) {
      assert.ok(!html.includes(word), word);
    }

    // Sent by the browser, the form would be a POST, with the token in its body and not in an
    // address, and the server refuses it. It is not sent: without the script "Sign in" stays
    // disabled, and a line says why.
    const form = still.getElementById("login-form"), go = form.querySelector('button[type="submit"]');
    assert.deepStrictEqual([form.getAttribute("method"), form.getAttribute("action")], ["post", "/"]);
    assert.ok(go.disabled && !still.getElementById("needs-script").hidden);
    assert.ok(still.getElementById("needs-script").textContent.includes("JavaScript"));
    const asForm = await fetch(base + "/", { method: "POST", redirect: "manual", body: "username=WireRoost+owner&password=not-a-token",
      headers: { "Content-Type": "application/x-www-form-urlencoded" } });
    assert.ok(asForm.status >= 400 && asForm.status < 500 && !asForm.headers.get("location"), "POST / answered " + asForm.status);
    assert.ok(!(await asForm.text()).includes("not-a-token"));
    // The page behind the form is out of reach of the keyboard and of a screen reader.
    assert.ok(still.getElementById("app").hasAttribute("inert"));
    // What a screen reader is told when it changes.
    assert.deepStrictEqual(["send-error", "login-error", "offline"].map(id => still.getElementById(id).getAttribute("role")),
      ["alert", "alert", "status"]);

    // The rows: the header, the two notices, the panes. Every child of the grid is on its row
    // by name, so a notice that appears cannot take the row of the panes. jsdom lays nothing
    // out; this is what the style sheet says.
    const rules = [...still.querySelector("style").sheet.cssRules];
    const plain = rules.filter(r => r.selectorText), inMedia = rules.filter(r => r.media);
    const declared = (e, prop) => plain.filter(r => e.matches(r.selectorText)).map(r => r.style.getPropertyValue(prop)).filter(Boolean).pop() || "";
    const app = still.getElementById("app");
    // (A style sheet that was read may write the 0 as 0px.)
    assert.strictEqual(declared(app, "grid-template-rows").replace("0px", "0"), "auto auto auto minmax(0, 1fr)");
    assert.deepStrictEqual(Object.fromEntries([...app.children].map(e => [e.id || e.localName, declared(e, "grid-row")])),
      { header: "1", offline: "2", banner: "3", "chats-pane": "4", main: "4", "requests-view": "4", "search-view": "4",
        "participants-view": "4", "agents-pane": "4" });
    for (const id of ["offline", "banner"]) assert.strictEqual(declared(still.getElementById(id), "grid-column"), "1 / -1", id);
    // The narrow layouts change the columns and leave the rows alone.
    assert.ok(inMedia.length >= 2);
    for (const r of inMedia.flatMap(m => [...m.cssRules])) {
      assert.ok(!r.style.getPropertyValue("grid-row") && !r.style.getPropertyValue("grid-template-rows"), r.selectorText);
    }

    // The banner: its text against its background has a contrast of 4.5:1 or more, in the
    // light colours and in the dark ones.
    const banner = still.getElementById("banner");
    assert.deepStrictEqual([declared(banner, "background"), declared(banner, "color")], ["var(--warn)", "var(--warn-text)"]);
    const light = plain.find(r => r.selectorText === ":root");
    const dark = inMedia.find(m => m.media.mediaText.includes("prefers-color-scheme: dark")).cssRules[0];
    const luminance = hex => {
      const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(v => v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    for (const [name, colours] of [["light", light], ["dark", dark]]) {
      const [back, text] = ["--warn", "--warn-text"].map(v => colours.style.getPropertyValue(v).trim());
      assert.ok(/^#[0-9a-f]{6}$/.test(back) && /^#[0-9a-f]{6}$/.test(text), name);
      const [hi, lo] = [luminance(back), luminance(text)].sort((x, y) => y - x);
      assert.ok((hi + 0.05) / (lo + 0.05) >= 4.5, `the banner in the ${name} colours: ${text} on ${back}`);
    }
  }

  // The page behind the sign-in form, the banner, and lists that stay as they are from poll to
  // poll: an entry that did not change is the same element, with the keyboard focus if it had
  // it; one that changed or moved gets the focus back.
  {
    const chatA = "ui-stay-" + run, chatB = "ui-stay-other-" + run, forOwner = "&to=" + encodeURIComponent(ownerName);
    const one = "ui/stay-" + run, two = "ui/stay-two-" + run, json = "ui/json-" + run;
    await post(chatA, "first");
    const asked = (await post(chatB, "who reads this?", "?type=request" + forOwner)).id;
    const { w, at, send } = await tabOf("", quickPolls);
    const focused = () => w.document.activeElement;
    // The script has run: the form could be used, and the page is within reach.
    assert.ok(!at("login-form").querySelector('button[type="submit"]').disabled && at("needs-script").hidden);
    assert.ok(!at("app").hasAttribute("inert"));

    // The banner of a server that is low on disk space comes with a chat list and goes with one.
    assert.strictEqual(at("banner").style.display, "none");
    w.__fetchHook = (url, init) => url !== "/chats" ? undefined : realFetch(url, init, w).then(async r => {
      const storage = { low: true, free_mb: 150, disk_free_mb: 120, reusable_mb: 30, min_free_mb: 200 };
      return new Response(JSON.stringify({ ...(await r.json()), storage }), { status: 200, headers: { "Content-Type": "application/json" } });
    });
    await until(() => at("banner").style.display === "block", "the banner", 10000);
    assert.strictEqual(at("banner").textContent, "Low space on the server disk (120 MB free on the disk and 30 MB inside the database, " +
      "threshold 200 MB). New messages are not accepted, reading still works.");
    w.__fetchHook = null;
    await until(() => at("banner").style.display === "none", "the banner gone", 10000);

    // A server with more chats than one answer lists says so under the list.
    assert.strictEqual(at("chats-more").textContent, "");
    w.__fetchHook = (url, init) => url !== "/chats" ? undefined : realFetch(url, init, w).then(async r => {
      const page = await r.json();
      return new Response(JSON.stringify({ ...page, chats: page.chats.slice(0, 2), has_more: true }), { status: 200, headers: { "Content-Type": "application/json" } });
    });
    await until(() => at("chats-more").textContent === "Only the 2 most recently used chats are listed. Open an older one by its name.", "the note under the list", 10000);
    w.__fetchHook = null;
    await until(() => at("chats-more").textContent === "", "the note gone", 10000);

    // The chat list.
    const entry = name => [...w.document.querySelectorAll(".chat-item")].find(b => b.querySelector(".name").textContent === name);
    const same = (now, before) => now.length === before.length && now.every((e, i) => e === before[i]);
    await until(() => entry(chatA) && entry(chatB), "both chats in the list", 10000);
    const kept = entry(chatA), list = [...w.document.querySelectorAll(".chat-item")];
    const people = () => [...w.document.querySelectorAll(".agent")].map(e => [e, e.textContent]);
    const peopleBefore = people();
    kept.focus();
    await pollsOn(w, "polls with nothing new");
    assert.ok(same([...w.document.querySelectorAll(".chat-item")], list), "the entries of the chat list are the same elements");
    assert.strictEqual(focused(), kept);
    // On the right, an entry is made anew only when its text changes ("12 s ago"); the
    // owner's own, with its last request "just now", does not.
    const peopleNow = people();
    assert.strictEqual(peopleNow.length, peopleBefore.length);
    peopleNow.forEach(([e, text], i) => assert.ok(text !== peopleBefore[i][1] || e === peopleBefore[i][0], text));
    assert.ok(peopleNow.some(([e, text], i) => e === peopleBefore[i][0] && text.startsWith(ownerName + " (owner)")));
    // Another chat gets a message and moves to the top: the entry with the focus is not touched.
    await post(chatB, "second");
    await until(() => w.document.querySelector(".chat-item .name").textContent === chatB && entry(chatB).textContent.includes("messages: 2"),
      "the other chat on top", 10000);
    assert.ok(entry(chatA) === kept && focused() === kept);
    // Its own chat gets one: its entry is made anew, moves to the top, and has the focus.
    await post(chatA, "second");
    await until(() => entry(chatA) !== kept && w.document.querySelector(".chat-item") === entry(chatA), "the entry made anew", 10000);
    assert.strictEqual(focused(), entry(chatA));
    // A click opens the chat; marking it as the open one leaves the element where it is.
    const open2 = entry(chatA);
    open2.click();
    await until(() => w.document.querySelectorAll("#feed .msg").length === 2 && !entry(chatA).querySelector(".badge") &&
      [...w.document.querySelectorAll("#readers .reader")].some(e => e.textContent.includes("\u2713")), "the chat open and read", 10000);
    await pollsOn(w, "polls with the chat open");
    assert.ok(focused().classList.contains("chat-item") && focused().classList.contains("active") && focused() === entry(chatA));

    // The line of readers.
    const readers = [...at("readers").children];
    assert.ok(readers.length >= 3 && readers[0].textContent === "Read:");
    await pollsOn(w, "polls of the readers");
    assert.ok(same([...at("readers").children], readers), "the readers are the same elements");

    // The unanswered requests. A request that is read by its addressee is shown anew, and the
    // focus goes with it.
    at("requests-open").click();
    const requests = () => [...w.document.querySelectorAll(".request-item")];
    const request = id => requests().find(b => b.dataset.id === String(id));
    await until(() => request(asked), "the request in the view", 10000);
    const before = request(asked), shown = requests();
    assert.ok(before.textContent.includes("not read yet"));
    before.focus();
    await pollsOn(w, "polls of the requests");
    assert.ok(same(requests(), shown) && focused() === before);
    const newer = (await post(chatA, "one more question", "?type=request")).id;
    await until(() => request(newer), "a new request above", 10000);
    assert.ok(request(asked) === before && focused() === before);
    assert.strictEqual((await fetch(base + `/c/${chatB}/ack?id=${asked}`, { method: "POST", headers: { Authorization: "Bearer " + ownerToken } })).status, 200);
    await until(() => request(asked) !== before && request(asked).textContent.includes("read by addressee"), "the request read", 10000);
    assert.strictEqual(focused(), request(asked));
    // "Show older" while its page is on the way: marked as disabled, but not disabled, so it
    // keeps the focus; a second click asks for nothing.
    for (let i = 0; i < 52; i++) await post(chatB, "question " + i, "?type=request");
    await until(() => requests().length === 50 && at("requests-older"), "a full page of requests", 10000);
    const older = at("requests-older"), reads = () => w.__requests.filter(r => r.url === "/requests").length;
    const readsBefore = reads();
    older.focus();
    older.click();
    older.click();
    assert.deepStrictEqual([reads(), older.getAttribute("aria-disabled"), older.disabled, focused() === older], [readsBefore + 1, "true", false, true]);
    await until(() => requests().length > 50, "the older requests", 10000);
    assert.ok(!at("requests-older") || !at("requests-older").hasAttribute("aria-disabled"));
    at("requests-close").click();
    // The server looks at so many requests a call: a page can be empty and still have more after
    // it. The page says so and goes on from next_before, not from the last request it shows.
    const answer = body => Promise.resolve(new Response(JSON.stringify(body), { status: 200, headers: { "Content-Type": "application/json" } }));
    const far = { id: 7, chat: chatA, from: "somebody", to: null, ts: "2026-01-01T00:00:00Z", preview: "long ago", truncated: false, read_by_addressee: null };
    w.__fetchHook = url => url === "/requests" ? answer({ requests: [], has_more: true, next_before: 4711 })
      : url === "/requests?before=4711" ? answer({ requests: [far], has_more: false, next_before: null }) : undefined;
    at("requests-open").click();
    await until(() => at("requests-list").textContent.startsWith("No unanswered requests found yet") && at("requests-older"), "an empty page with more after it", 10000);
    at("requests-older").click();
    await until(() => requests().length === 1 && request(7) && !at("requests-older"), "the request further back", 10000);
    w.__fetchHook = null;
    at("requests-close").click();

    // The managed participants: a row stays while it does not change. Every change the page
    // makes there is sent as JSON, also the one without a body.
    const manage = (method, path, body) => fetch(base + "/participants" + path, { method, body: body && JSON.stringify(body),
      headers: { Authorization: "Bearer " + ownerToken, "Content-Type": "application/json" } }).then(r => assert.ok(r.ok, method + path));
    const row = name => [...w.document.querySelectorAll("#participants-list .person")].find(p => p.dataset.name === name);
    await manage("POST", "", { name: one, chats: ["ui-stay"] });
    at("participants-open").click();
    await until(() => row(one) && row(ownerName), "the participants", 10000);
    const rowBefore = row(one), edit = rowBefore.querySelector("button.edit");
    edit.focus();
    await pollsOn(w, "polls of the participants");
    assert.ok(row(one) === rowBefore && focused() === edit);
    await manage("POST", "", { name: two, chats: ["ui-stay"] });
    await until(() => row(two), "a second participant", 10000);
    assert.ok(row(one) === rowBefore && focused() === edit);
    await manage("PATCH", "", { name: one, chats: ["ui-stay-x"] });
    await until(() => row(one) !== rowBefore && row(one).textContent.includes("chats: ui-stay-x"), "the row with other chats", 10000);
    assert.strictEqual(focused(), row(one).querySelector("button.edit"));

    const types = [];
    w.__fetchHook = (url, init) => {
      const method = init.method || "GET";
      if (url.startsWith("/participants") && method !== "GET") types.push([method, pathOf(url), new Headers(init.headers).get("Content-Type")]);
      return undefined;
    };
    at("participant-name").value = json;
    at("participant-chats").value = "ui-stay";
    send(at("participant-form"));
    await until(() => !at("reveal").hidden && row(json), "the new participant", 10000);
    const press = (cls, value) => {
      row(json).querySelector("button." + cls).click();
      if (value) row(json).querySelector("form input").value = value;
      send(row(json).querySelector("form"));
    };
    const firstToken = at("reveal").querySelector('[data-part="token"] pre').textContent;
    press("rotate");
    await until(() => !at("reveal").hidden && at("reveal").querySelector('[data-part="token"] pre').textContent !== firstToken, "a new token", 10000);
    press("edit", "ui-stay-y");
    await until(() => row(json).textContent.includes("chats: ui-stay-y"), "other chats", 10000);
    press("remove");
    await until(() => !row(json), "the participant removed", 10000);
    assert.deepStrictEqual(types, [["POST", "/participants", "application/json"], ["POST", "/participants/rotate", "application/json"],
      ["PATCH", "/participants", "application/json"], ["DELETE", "/participants", "application/json"]]);
    w.__fetchHook = null;
    for (const name of [one, two]) await manage("DELETE", "?name=" + encodeURIComponent(name));

    // A sign-out puts the page behind the form again, and the focus on the form.
    at("logout").focus();
    at("logout").click();
    assert.ok(at("app").hasAttribute("inert"));
    assert.strictEqual(focused(), at("token"));
    w.close();
    await dropChats(chatA, chatB);
  }

  // An answer to a send, to "Open" or to a deletion that comes after a sign-out is dropped:
  // the page asks nothing in the name of the one who left, says nothing about a cookie, and a
  // sign-in that is under way goes through.
  {
    const chat = "ui-left-" + run, fresh2 = "ui-left-new-" + run;
    await post(chat, "before anyone leaves");
    for (const what of ["send", "open", "delete"]) {
      const { w, at, send } = await tabOf("#chat=" + chat);
      await until(() => w.document.querySelectorAll("#feed .msg").length >= 1, "the chat: " + what);
      const [method, path] = what === "send" ? ["POST", "/c/" + chat] : what === "open" ? ["GET", "/c/" + fresh2] : ["DELETE", "/c/" + chat];
      // The server answers at once, while the session is there; the page gets the answer later.
      let deliver, caught = false;
      const later = new Promise(r => { deliver = r; });
      w.__fetchHook = (url, init) => {
        if ((init.method || "GET") !== method || pathOf(url) !== path) return undefined;
        w.__fetchHook = null;
        caught = true;
        const answer = realFetch(url, init, w);
        return later.then(() => answer);
      };
      if (what === "send") {
        at("text").value = "sent before leaving";
        send(at("composer"));
      } else if (what === "open") {
        at("new-chat-name").value = fresh2;
        send(at("new-chat"));
      } else {
        w.__promptAnswer = chat;
        at("delete-chat").click();
      }
      await until(() => caught, "the request on its way: " + what);
      await sleep(200);
      at("logout").click();
      await until(() => !w.__jar.size, "the session ended: " + what);
      // The next sign-in is waiting for its session when the old answer comes.
      let admit, asking = false;
      const admitted = new Promise(r => { admit = r; });
      w.__fetchHook = (url, init) => {
        if (url !== "/session" || init.method !== "POST") return undefined;
        w.__fetchHook = null;
        asking = true;
        return admitted.then(() => realFetch(url, init, w));
      };
      at("token").value = ownerToken;
      send(at("login-form"));
      await until(() => asking, "the next sign-in under way: " + what);
      const from = w.__requests.length;
      deliver();
      await sleep(400);
      assert.deepStrictEqual(w.__requests.slice(from), [], what);
      assert.deepStrictEqual([at("login-error").textContent, at("login").style.display !== "none", w.__alert], ["", true, undefined], what);
      admit();
      await until(() => at("login").style.display === "none", "the sign-in that was under way: " + what);
      assert.strictEqual(at("login-error").textContent, "", what);
      w.close();
    }
    await dropChats(chat, fresh2);
  }

  // A request that is never answered ends after its time, and the polls go on. A poll in
  // which the server answered nothing shows "No connection to the server"; the next one with an
  // answer takes the line away. A long download is not cut once its answer has begun.
  {
    const chat = "ui-lost-" + run;
    await post(chat, "L".repeat(200000));
    // The clock of this window runs fast: 0.3 s for the 20 s of a request, 0.15 s between polls.
    const w = open(base + "/#chat=" + chat, new Map(), null, clock({ 20000: 300, 3000: 150 })).window;
    const at = id => w.document.getElementById(id), never = () => new Promise(() => {});
    const signIn = () => {
      at("token").value = ownerToken;
      at("login-form").dispatchEvent(new w.Event("submit", { bubbles: true, cancelable: true }));
    };
    // A body that comes after `ms`, unless the page gives the request up before.
    const slow = (init, text, ms, cut = () => {}) => new Response(new ReadableStream({ start(c) {
      init.signal.addEventListener("abort", () => { cut(); try { c.error(new Error("cut")); } catch (e) { /* closed */ } });
      setTimeout(() => { try { c.enqueue(new TextEncoder().encode(text)); c.close(); } catch (e) { /* cut */ } }, ms);
    } }), { status: 200 });
    const lost = () => at("offline").textContent, chatLists = () => w.__requests.filter(r => r.url === "/chats").length;
    const morePolls = async (n, what) => {
      const from = chatLists();
      await until(() => chatLists() >= from + n, what, 10000);
    };

    // A sign-in that gets no answer says so, and the next one works.
    w.__fetchHook = url => url === "/session" ? never() : undefined;
    signIn();
    await until(() => at("login-error").textContent === "Could not sign in: no answer from the server in 20 seconds", "the sign-in given up");
    w.__fetchHook = null;
    signIn();
    await until(() => at("login").style.display === "none", "sign-in");
    await until(() => w.document.querySelector("#feed .msg"), "the chat");
    await morePolls(2, "polls");
    assert.strictEqual(lost(), "");

    // "Show in full": the text takes three times the limit to arrive and is shown.
    const load = [...w.document.querySelectorAll("#feed .msg .tools button")].find(b => b.textContent.startsWith("Show in full"));
    w.__fetchHook = (url, init) => { w.__fetchHook = null; return Promise.resolve(slow(init, "the whole text", 900)); };
    load.click();
    await until(() => w.document.querySelector("#feed .msg pre").textContent === "the whole text", "a long download that is not cut");
    // Any other answer has to be whole within the limit: this one is given up, and the polls go on.
    let cut = false;
    w.__fetchHook = (url, init) => {
      if (url !== "/inbox") return undefined;
      w.__fetchHook = null;
      return Promise.resolve(slow(init, JSON.stringify({ inbox: [] }), 5000, () => { cut = true; }));
    };
    await until(() => cut, "an answer that does not end, given up");
    await morePolls(2, "polls after it");
    assert.strictEqual(lost(), "");

    // One request of every poll is never answered: the polls go on, and the server is there.
    w.__fetchHook = url => url === "/agents" ? never() : undefined;
    await morePolls(3, "polls past a request without an answer");
    assert.strictEqual(lost(), "");
    // Nothing is answered.
    w.__fetchHook = never;
    await until(() => lost() === "No connection to the server. The page keeps trying.", "the notice", 10000);
    await morePolls(2, "polls without the server");
    w.__fetchHook = null;
    await until(() => lost() === "", "the notice gone", 10000);
    // A proxy in front that cannot reach the server.
    w.__fetchHook = () => Promise.resolve(new Response("", { status: 502 }));
    await until(() => lost().startsWith("No connection to the server"), "the notice behind a proxy", 10000);
    // Requests that cannot even be sent.
    w.__fetchHook = () => Promise.reject(new TypeError("fetch failed"));
    await morePolls(3, "polls that cannot be sent");
    assert.ok(lost().startsWith("No connection to the server"));
    w.__fetchHook = null;
    await until(() => lost() === "", "the notice gone again", 10000);
    assert.strictEqual(at("login").style.display, "none");
    // A sign-out takes the line away with everything else.
    w.__fetchHook = never;
    await until(() => lost() !== "", "the notice once more", 10000);
    at("logout").click();
    assert.strictEqual(lost(), "");
    w.close();
    await dropChats(chat);
  }

  // What arrives below the edge of a feed that is scrolled back is not acknowledged and stays
  // unread, until the user scrolls down to it.
  {
    const chat = "ui-below-" + run, forOwner = "?to=" + encodeURIComponent(ownerName);
    const m1 = (await post(chat, "seen at once")).id;
    // jsdom lays nothing out. Here the feed ends 400 px down, and of every message after the
    // one named in __edgeId only 10 px are above that edge, less than its first line.
    const { w, at } = await tabOf("#chat=" + chat, w => {
      quickPolls(w);
      w.__edgeId = Infinity;
      const box = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 0, width: 0, x: 0, y: top });
      w.Element.prototype.getBoundingClientRect = function () {
        if (this.id === "feed") return box(0, 400);
        if (this.classList.contains("msg")) return box(Number(this.dataset.id) > w.__edgeId ? 390 : 300, 60);
        return box(0, 0);
      };
    });
    const acks = () => w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`)).map(r => Number(r.url.split("id=")[1]));
    const mark = () => {
      const b = [...w.document.querySelectorAll(".chat-item")].find(b => b.querySelector(".name").textContent === chat);
      return b && b.querySelector(".badge") ? b.querySelector(".badge").textContent : null;
    };
    const scrollTo = id => {
      w.__edgeId = id;
      at("feed").dispatchEvent(new w.Event("scroll"));
    };
    await until(() => acks().length === 1 && mark() === null, "the chat read as it opens", 10000);
    assert.deepStrictEqual(acks(), [m1]);
    await leftInbox(chat);

    w.__edgeId = m1;                                               // scrolled back: what comes now is below the edge
    const m2 = (await post(chat, "below the edge")).id, m3 = (await post(chat, "further below", forOwner)).id;
    await until(() => at("feed").textContent.includes("further below") && mark() === "2 · @1", "new messages below the edge, unread", 10000);
    await pollsOn(w, "polls with the feed scrolled back");
    assert.deepStrictEqual(acks(), [m1]);
    assert.strictEqual((await inInbox(chat)).unread, 2);
    assert.match(await titleAgrees(w), /^\(\d+\) WireRoost$/);
    // Scrolling down acknowledges what comes into view, at once (the poller is held), and no more.
    let releasePoll = await holdPoll(w);
    scrollTo(m2);
    await until(() => acks().length === 2, "the first of them read by scrolling", 2000);
    releasePoll();
    await until(() => mark() === "1 · @1", "the other one still unread", 10000);
    await pollsOn(w, "polls with one message below the edge");
    assert.deepStrictEqual(acks(), [m1, m2]);
    assert.strictEqual((await inInbox(chat)).unread, 1);
    releasePoll = await holdPoll(w);
    scrollTo(Infinity);
    await until(() => acks().length === 3 && mark() === null, "the end of the feed read", 2000);
    releasePoll();
    assert.deepStrictEqual(acks(), [m1, m2, m3]);
    await leftInbox(chat);
    await titleAgrees(w);
    w.close();
    await dropChats(chat);
  }

  // Scrolling through many unread messages acknowledges them with one request at a time and a
  // pause between two, each for the newest message seen by then, and reads the lists again after
  // an acknowledgement only when nothing more waits: a few requests, not three for every message.
  {
    const chat = "ui-scroll-" + run, COUNT = 40, PAUSE = 500;
    const m1 = (await post(chat, "seen at once")).id;
    const { w, at } = await tabOf("#chat=" + chat, w => {
      quickPolls(w);
      w.__edgeId = Infinity;
      const box = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 0, width: 0, x: 0, y: top });
      w.Element.prototype.getBoundingClientRect = function () {
        if (this.id === "feed") return box(0, 400);
        if (this.classList.contains("msg")) return box(Number(this.dataset.id) > w.__edgeId ? 390 : 300, 60);
        return box(0, 0);
      };
    });
    const isAck = r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`);
    const acks = (from = 0) => w.__requests.slice(from).filter(isAck).map(r => Number(r.url.split("id=")[1]));
    const mark = () => {
      const b = [...w.document.querySelectorAll(".chat-item")].find(b => b.querySelector(".name").textContent === chat);
      return b && b.querySelector(".badge") ? b.querySelector(".badge").textContent : null;
    };
    await until(() => acks().length === 1 && mark() === null, "the chat read as it opens", 10000);
    await leftInbox(chat);
    w.__edgeId = m1;                                               // scrolled back
    const ids = [];
    for (let i = 0; i < COUNT; i++) ids.push((await post(chat, "unread " + i)).id);
    await until(() => at("feed").textContent.includes("unread " + (COUNT - 1)) && mark() === String(COUNT), "the messages below the edge, unread", 10000);
    assert.deepStrictEqual(acks(), [m1]);
    // No poll reads the lists meanwhile: what is counted below is what the scrolling asked for.
    const releasePoll = await holdPoll(w);
    // How many acknowledgements are on their way at once.
    let open = 0, most = 0;
    w.__fetchHook = (url, init) => {
      if (!isAck({ method: init.method || "GET", url })) return undefined;
      most = Math.max(most, ++open);
      const answer = realFetch(url, init, w), done = () => { open--; };
      answer.then(done, done);
      return answer;
    };
    const from = w.__requests.length, began = Date.now();
    for (const id of ids) {
      w.__edgeId = id;
      at("feed").dispatchEvent(new w.Event("scroll"));
      await sleep(20);
    }
    await until(() => acks(from).slice(-1)[0] === ids[COUNT - 1] && mark() === null, "the end of the feed read", 5000);
    const took = Date.now() - began;
    await leftInbox(chat);
    await sleep(2 * PAUSE);                                        // nothing follows the last one
    w.__fetchHook = null;
    const during = w.__requests.slice(from), sent = acks(from);
    // The first step is acknowledged at once, every later one after the pause.
    assert.ok(sent.length >= 2 && sent.length <= 2 + Math.ceil(took / PAUSE), `${sent.length} acknowledgements in ${took} ms`);
    assert.ok(sent.every((id, i) => ids.includes(id) && (i === 0 || id > sent[i - 1])), String(sent));
    assert.strictEqual(sent[0], ids[0]);
    assert.strictEqual(most, 1);
    for (const path of ["/chats", "/inbox"]) {
      const reads = during.filter(r => r.method === "GET" && pathOf(r.url) === path).length;
      assert.ok(reads >= 1 && reads <= sent.length, `${reads} reads of ${path} for ${sent.length} acknowledgements`);
    }
    assert.strictEqual(during.length, during.filter(r => isAck(r) || ["/chats", "/inbox"].includes(pathOf(r.url))).length);
    releasePoll();
    await titleAgrees(w);
    w.close();
    await dropChats(chat);
  }

  // A chat opened for one of its messages shows that message, not its end: what comes after it
  // and was never on the screen is not acknowledged, also when the message is on an earlier page.
  for (const [what, before, after] of [["near", 3, 4], ["far", 2, 60]]) {
    const chat = `ui-jump-${what}-${run}`, forOwner = "?type=request&to=" + encodeURIComponent(ownerName);
    for (let i = 0; i < before; i++) await post(chat, "before " + i);
    const asked = (await post(chat, "the request", forOwner)).id;
    for (let i = 0; i < after; i++) await post(chat, "after " + i);
    // A stand-in for layout: a message above the lower edge is on the screen. Scrolling to a
    // message puts the edge right below it.
    const { w, at } = await tabOf("", w => {
      quickPolls(w);
      w.__edgeId = Infinity;
      const box = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 0, width: 0, x: 0, y: top });
      w.Element.prototype.getBoundingClientRect = function () {
        if (this.id === "feed") return box(0, 400);
        if (this.classList.contains("msg")) return box(Number(this.dataset.id) > w.__edgeId ? 900 : 300, 60);
        return box(0, 0);
      };
      w.Element.prototype.scrollIntoView = function () { w.__edgeId = Number(this.dataset.id); };
    });
    const acks = () => w.__requests.filter(r => r.method === "POST" && r.url.startsWith(`/c/${chat}/ack?`)).map(r => Number(r.url.split("id=")[1]));
    at("requests-open").click();
    const item = () => [...w.document.querySelectorAll(".request-item")].find(b => b.dataset.id === String(asked));
    await until(item, "the request in the list", 10000);
    item().click();
    await until(() => w.__edgeId === asked && acks().length, "the message shown and acknowledged, " + what, 10000);
    await pollsOn(w, "polls after the jump");
    assert.deepStrictEqual([...new Set(acks())], [asked], what);
    assert.strictEqual((await inInbox(chat)).unread, after);
    w.close();
    await dropChats(chat);
  }

  // The feed goes on following new messages after another view was in its place, and after the
  // line of readers made it lower; a feed that was scrolled back stays where it was.
  {
    const chat = "ui-follow-" + run;
    await post(chat, "first");
    // jsdom lays nothing out: here a message is 100 px high, and the feed 400 px or, while
    // another view is in its place, nothing.
    const { w, at } = await tabOf("#chat=" + chat, w => {
      quickPolls(w);
      w.__high = 400;
      w.__lines = 100;
      const isFeed = e => e.id === "feed", shown = () => w.document.body.dataset.pane === "feed" ? w.__high : 0;
      const define = (name, get, set) => Object.defineProperty(w.Element.prototype, name, { configurable: true, get, set });
      define("clientHeight", function () { return isFeed(this) ? shown() : 0; });
      define("scrollHeight", function () { return isFeed(this) && shown() ? this.querySelectorAll(".msg").length * w.__lines : 0; });
      define("clientWidth", function () { return isFeed(this) && shown() ? 80000 / w.__lines : 0; });
      let top = 0;
      define("scrollTop", function () { return isFeed(this) && shown() ? top : 0; },
        function (y) { if (isFeed(this) && shown()) top = Math.max(0, Math.min(y, this.scrollHeight - shown())); });
    });
    const feed = at("feed"), below = () => feed.scrollHeight - feed.scrollTop - feed.clientHeight;
    const more = async (n, text) => {
      for (let i = 0; i < n; i++) await post(chat, text + " " + i);
      await until(() => feed.textContent.includes(text + " " + (n - 1)), text, 10000);
    };
    await until(() => feed.textContent.includes("first"), "the chat", 10000);
    await more(8, "followed");
    assert.strictEqual(below(), 0);
    for (const [open, close] of [["requests-open", "requests-close"], ["participants-open", "participants-close"]]) {
      at(open).click();
      await more(3, "behind " + open);
      at(close).click();
      assert.strictEqual(below(), 0, "back from " + open);
      await more(1, "after " + open);
      assert.strictEqual(below(), 0, "following after " + open);
    }
    w.__high = 250;
    await more(1, "in a lower feed");
    assert.strictEqual(below(), 0);
    w.__lines = 160;                                               // a narrower one: the texts take more lines
    await more(1, "in a narrower feed");
    assert.strictEqual(below(), 0);
    // Unfolding a message is not a wish to see its end, also when that brings a scrollbar, which
    // makes the feed narrower.
    await post(chat, Array.from({ length: 40 }, (_, i) => "line " + i).join("\n"));
    await until(() => feed.textContent.includes("line 39"), "a long message", 10000);
    assert.strictEqual(below(), 0);
    const place = feed.scrollTop, unfold = [...feed.querySelectorAll("button")].find(b => b.textContent === "Expand");
    unfold.addEventListener("click", () => { w.__lines = 170; }, { capture: true });
    unfold.click();
    assert.deepStrictEqual([unfold.textContent, feed.scrollTop], ["Collapse", place]);
    // Scrolled back: neither a message nor another view moves it.
    feed.scrollTop = 100;
    feed.dispatchEvent(new w.Event("scroll"));
    await more(1, "not followed");
    at("requests-open").click();
    await more(1, "nor behind the requests");
    at("requests-close").click();
    assert.strictEqual(feed.scrollTop, 100);
    w.close();
    await dropChats(chat);
  }

  // The feed of a chat that stays open keeps its newest 400 messages: earlier ones leave it as
  // new ones arrive, and "Show earlier" brings them back. "Show earlier" stays the same button
  // while there is something earlier, with the focus.
  {
    const chat = "ui-many-" + run, ids = [];
    for (let i = 0; i < 16; i++) {
      ids.push(...(await Promise.all(Array.from({ length: 30 }, (_, k) => post(chat, "message " + (i * 30 + k))))).map(r => r.id));
    }
    ids.sort((a, b) => a - b);
    const { w, at } = await tabOf("#chat=" + chat);
    const shown = () => [...w.document.querySelectorAll("#feed .msg")].map(n => Number(n.dataset.id));
    const one = async text => {
      ids.push((await post(chat, text)).id);
      await until(() => at("feed").textContent.includes(text), text, 10000);
    };
    await until(() => shown().length === 50 && at("older"), "the newest page", 10000);
    const older = at("older");
    older.focus();
    for (let pages = 2; pages <= 9; pages++) {
      older.click();
      await until(() => shown().length === pages * 50, "page " + pages + " of the history", 10000);
      assert.ok(at("older") === older && w.document.activeElement === older, "page " + pages);
    }
    // Someone who reads earlier messages keeps them: nothing went while they were loaded.
    assert.deepStrictEqual(shown(), ids.slice(-450));
    // A message whose button has the focus stays, and so does everything after it.
    w.document.querySelector("#feed .msg .tools button:last-child").focus();
    await one("one more");
    assert.deepStrictEqual(shown(), ids.slice(-451));
    // Without it, the next message that arrives takes the feed down to its newest 400.
    at("text").focus();
    await one("and another");
    assert.deepStrictEqual(shown(), ids.slice(-400));
    assert.ok(at("older"));
    at("older").click();
    await until(() => shown().length === 450, "the page before the first message kept", 10000);
    assert.deepStrictEqual(shown(), ids.slice(-450));
    await one("the last one");
    assert.deepStrictEqual(shown(), ids.slice(-400));
    w.close();
    await dropChats(chat);
  }
  // Files. "Attach a file" puts one into the draft of the chat; it goes with the message, with a
  // text or without one, and is sent once also when an answer is lost. A message shows the name,
  // the size and the SHA-256 of its file as text; the name saves the file, and the page shows
  // nothing of what is in it.
  {
    const chat = "ui-file-" + run, other = "ui-file-other-" + run;
    await post(chat, "before the files"); await post(other, "another chat");
    const saved = [];
    const { w, at, send } = await tabOf("#chat=" + chat, w => {
      w.URL.createObjectURL = blob => { saved.push({ blob }); return "blob:test/" + saved.length; };
      w.URL.revokeObjectURL = () => {};
      const click = w.HTMLAnchorElement.prototype.click;
      w.HTMLAnchorElement.prototype.click = function () {
        if (!this.href.startsWith("blob:")) return click.call(this);
        Object.assign(saved[saved.length - 1], { name: this.download, href: this.href, inPage: this.isConnected });
      };
    });
    const files = () => [...w.document.querySelectorAll("#feed .msg .file")];
    const say = () => at("send-error").textContent, chip = () => at("file-chip").style.display === "none" ? null : at("file-label").textContent;
    const choose = (name, bytes) => {
      Object.defineProperty(at("attach-input"), "files", { configurable: true, value: [new w.File([bytes], name)] });
      at("attach-input").dispatchEvent(new w.Event("change", { bubbles: true }));
    };
    const write = text => { at("text").value = text; at("text").dispatchEvent(new w.Event("input", { bubbles: true })); };
    const there = async () => (await (await agent(`/c/${chat}?limit=50`)).json()).messages;
    await until(() => at("feed").textContent.includes("before the files") && !at("attach").hidden, "the chat and the button");
    let asked = 0;
    at("attach-input").click = () => { asked++; };
    at("attach").click();
    assert.deepStrictEqual([asked, chip(), at("attach-input").hidden], [1, null, true]);

    // Without a text: the message names the file. Bytes of every kind, a name with markup in it.
    const bytes = Uint8Array.from({ length: 70000 }, (_, i) => (i * 7) % 256);
    const sha = b => require("crypto").createHash("sha256").update(b).digest("hex");
    choose("отчёт <img src=x onerror=window.__xss=1>.html", bytes);
    assert.strictEqual(chip(), "отчёт <img src=x onerror=window.__xss=1>.html (68.4 KiB)");
    await sleep(100);
    send(at("composer"));
    assert.ok(chip().startsWith("Sending "), chip());
    await until(() => files().length === 1, "the file in the feed");
    let [m] = (await there()).slice(-1);
    const name = m.attachments[0].name;
    assert.deepStrictEqual([m.text, m.attachments[0].size, m.attachments[0].sha256], ["Attached: " + name, 70000, sha(bytes)]);
    assert.deepStrictEqual([chip(), say(), at("text").value], [null, "", ""]);
    const [shown] = files(), link = shown.querySelector("button");
    assert.strictEqual(shown.textContent, name + " 68.4 KiB · SHA-256 " + sha(bytes));
    // Nothing to open past the check of the SHA-256: no link to the file anywhere on the page.
    assert.deepStrictEqual([link.textContent, link.type], [name, "button"]);
    assert.strictEqual(w.document.querySelector("a[href*=attachments], [src*=attachments]"), null);
    assert.deepStrictEqual([shown.querySelector("img, script, iframe, object, embed, video, audio"), w.__xss], [null, undefined]);

    // The name saves the file, as bytes of no type; the feed stays as it is.
    link.dispatchEvent(new w.MouseEvent("click", { bubbles: true, cancelable: true }));
    await until(() => saved.length === 1 && saved[0].name, "the file saved");
    assert.deepStrictEqual([saved[0].name, saved[0].blob.type, saved[0].blob.size, saved[0].inPage], [name, "application/octet-stream", 70000, false]);
    await until(() => shown.textContent.endsWith(sha(bytes)), "the end of the download");
    assert.strictEqual(files().length, 1);

    // With a text, a recipient and a type; the first answer is lost, and the second send stores nothing.
    at("to").value = agentName; at("to").dispatchEvent(new w.Event("change"));
    at("kind").value = "result"; at("kind").dispatchEvent(new w.Event("change"));
    write("с текстом\nв две строки");
    choose("log.bin", Uint8Array.of(0, 255, 10, 13));
    await sleep(100);
    const sent = [];
    w.__fetchHook = (url, init) => {
      if (init.method !== "POST" || !url.includes("/attachments")) return undefined;
      sent.push([url, init.headers["Idempotency-Key"]]);
      const answer = realFetch(url, init, w);
      return sent.length === 1 ? answer.then(() => Promise.reject(new w.TypeError("Failed to fetch"))) : answer;
    };
    send(at("composer"));
    await until(() => say() === "Not sent: the server is unreachable. Sending again will not create a duplicate.", "the lost answer");
    assert.strictEqual(chip(), "log.bin (4 bytes)");
    // Another chat has a draft of its own, without the file.
    at("new-chat-name").value = other; send(at("new-chat"));
    await until(() => at("feed").textContent.includes("another chat"), "the other chat");
    assert.deepStrictEqual([chip(), at("text").value], [null, ""]);
    at("new-chat-name").value = chat; send(at("new-chat"));
    await until(() => files().length === 2, "the chat again");
    assert.deepStrictEqual([chip(), at("text").value], ["log.bin (4 bytes)", "с текстом\nв две строки"]);
    send(at("composer"));
    await until(() => chip() === null && at("text").value === "", "the send repeated");
    w.__fetchHook = null;
    assert.ok(sent.length === 2 && sent[0][1] === sent[1][1] && sent[0][0] === sent[1][0], JSON.stringify(sent));
    assert.ok(sent[0][0].includes("name=log.bin") && !sent[0][0].includes(encodeURIComponent("с")), sent[0][0]);
    [m] = (await there()).slice(-1);
    assert.deepStrictEqual([(await there()).length, m.text, m.to, m.type, m.attachments[0].sha256],
      [3, "с текстом\nв две строки", agentName, "result", sha(Uint8Array.of(0, 255, 10, 13))]);

    // A file that cannot go is refused at once, and one that was chosen can be taken back.
    choose("big.iso", new Uint8Array(4 * 1024 * 1024 + 1));
    assert.ok(say().startsWith("Not attached: big.iso has 4.0 MiB, and this server takes files up to 4 MiB."), say());
    choose("nothing", new Uint8Array(0));
    assert.deepStrictEqual([chip(), say()], [null, "Not attached: nothing is empty, or is not a file."]);
    choose("fine.txt", Uint8Array.of(1));
    assert.deepStrictEqual([chip(), say()], ["fine.txt (1 byte)", ""]);
    at("file-clear").click();
    assert.strictEqual(chip(), null);
    send(at("composer"));                                          // neither a text nor a file: nothing to send
    // What the server refuses stays in the composer with its words.
    choose("full.bin", Uint8Array.of(1, 2));
    await sleep(100);
    w.__fetchHook = (url, init) => init.method === "POST" && url.includes("/attachments")
      ? Promise.resolve(new Response('{"error":"no room for files"}', { status: 507 })) : undefined;
    send(at("composer"));
    await until(() => say() === "Not sent: no room for files", "the refusal");
    assert.strictEqual(chip(), "full.bin (2 bytes)");
    at("file-clear").click();
    assert.strictEqual((await there()).length, 3);

    // A download that fails says why, and works again; a file that is gone has no link.
    w.__fetchHook = url => url === m.attachments[0].url ? Promise.resolve(new Response('{"error":"it is gone"}', { status: 410 })) : undefined;
    const second = files()[1];
    const get = () => second.querySelector("button").dispatchEvent(new w.MouseEvent("click", { bubbles: true, cancelable: true }));
    get();
    await until(() => second.textContent.endsWith(" · Could not download: it is gone"), "the failed download");
    // One whose bytes are not those with the SHA-256 in the message is not saved. The page works that out by
    // itself: crypto.subtle is only there over HTTPS.
    assert.ok(!(w.crypto && w.crypto.subtle), "a page as over plain HTTP");
    for (const wrong of [Uint8Array.of(0, 255, 10, 12), Uint8Array.of(0, 255, 10), new Uint8Array(0)]) {
      w.__fetchHook = url => url === m.attachments[0].url ? Promise.resolve(new Response(wrong, { status: 200 })) : undefined;
      get();
      await until(() => second.textContent.endsWith("is not the one shown here"), "the damaged download");
      assert.ok(second.textContent.includes(" · Could not download: the file came damaged and is not saved"), second.textContent);
      assert.strictEqual(saved.length, 1);
      w.__fetchHook = () => undefined;
      second.querySelector("[role=status]").textContent = "";
    }
    w.__fetchHook = null;
    get();
    await until(() => saved.length === 2 && saved[1].name === "log.bin", "the download after it");
    // The function that works it out, over lengths around the blocks of SHA-256 and over a large file.
    const code = html.slice(html.indexOf("  var SHA256_K"), html.indexOf("  // Has the browser save these bytes"));
    const sha256 = new Function(code + "; return sha256;")();
    for (const n of [0, 1, 3, 54, 55, 56, 57, 63, 64, 65, 118, 119, 120, 127, 128, 129, 5000003]) {
      const random = new Uint8Array(require("crypto").randomBytes(n));
      assert.strictEqual(sha256(random.buffer), sha(random), n + " bytes");
    }
    w.__fetchHook = (url, init) => (init.method || "GET") === "GET" && pathOf(url) === "/c/" + chat && url.includes("after=")
      ? realFetch(url, init, w).then(r => r.json()).then(page => {
        for (const x of page.messages) for (const f of x.attachments || []) f.expired = true;
        return new Response(JSON.stringify(page), { status: 200 });
      }) : undefined;
    await agent(`/c/${chat}/attachments?name=old.txt`, { method: "POST", body: "old" });
    await until(() => files().length === 3, "the file that is gone", 10000);
    assert.ok(!files()[2].querySelector("a, button") && files()[2].textContent.endsWith(" · no longer on the server"), files()[2].textContent);
    w.__fetchHook = null;
    // A server that takes no files, or an older one that does not say: no button.
    w.__fetchHook = (url, init) => url === "/chats" ? realFetch(url, init, w).then(r => r.json()).then(c => {
      delete c.storage.attachment_max_mb;
      return new Response(JSON.stringify(c), { status: 200 });
    }) : undefined;
    await until(() => at("attach").hidden, "no button", 15000);
    w.close();
    await dropChats(chat, other);
  }
  console.log("page: all checks passed");
  process.exit(0);
})().catch(e => { console.error("page: ERROR", e); process.exit(1); });
