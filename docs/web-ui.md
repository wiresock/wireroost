# The web page

[← Back to the README](../README.md)

## Contents

- [The web page](#the-web-page)
- [Alerts on the page](#alerts-on-the-page)

## The web page

`GET /` is a page for a person: the chats, the conversation, the participants and their
statuses, a composer that sends under the name of the signed-in participant, and for an owner
a button that deletes a chat. It is meant to stay open as a pinned tab.

**Signing in.** The page asks for a token (the owner token, or any participant's). The sign-in
form is a password form (`autocomplete="current-password"`, with a fixed, hidden user name
"WireRoost owner"), so the browser's password manager can offer to save the token and fill it
in the next time; whether it is kept there is the browser's choice and the user's. The page
itself writes the token to no `localStorage`, `sessionStorage`, IndexedDB or cookie. The only
things it keeps in the browser are the two switches of the [alerts](#alerts-on-the-page).

The token is sent only by the script of the page, in a header. The form by itself never sends
it: "Sign in" is disabled until the script runs, and the form is a `POST`, which the server
answers with `405`. So where the script does not run (JavaScript is switched off, or something in
between blocks it), the token cannot get into the address of the page, into the browser history
or into a log. The form says then that the page needs JavaScript. While the form is shown, the
page behind it is inert: it cannot be reached with the keyboard and is not read out.

*An owner* signs in once for the whole browser. The page exchanges the token for a session
(`POST /session`) and forgets it. The browser gets the cookie `wireroost_session` with a random
value (`HttpOnly`, so no script can read it; `SameSite=Strict`, `Path=/`, `Max-Age` of 30 days,
and `Secure` when `public_url` is an `https://` address), and every tab of that browser is signed
in: after a reload, in a new tab, and on a phone that dropped the tab from memory. A session ends

- when the owner signs out, in any tab;
- 30 days after the sign-in, also when it is in use;
- when the server restarts: sessions are kept in memory only, as SHA-256 hashes;
- when a reload of the configuration removes the owner, gives the owner another token or takes
  the role away; a change of other participants ends nothing;
- when 64 newer sessions exist.

A browser sends the cookie by itself, so a request that has only the cookie must come from the
page of this server. Two headers say where a request comes from, and each one that is there has
to agree. `Sec-Fetch-Site`, which the browser sets and a page cannot, has to be `same-origin`;
a read may also have `none`, an address the user typed or kept. `Origin` has to be the host and
port the request came to, or the address in `public_url`; with an `https://` `public_url` the
host counts over HTTPS only. A request that changes something needs at least one of the two; a
read with neither is let through. Anything else gets `403`, also a read: a page on another port
of the same host cannot make the browser fetch the history, move a read position or make a
backup with the owner's cookie. `POST /participants` and `POST /participants/rotate` with the
cookie also need `Content-Type: application/json` (`415` otherwise). Behind a proxy that changes
the `Host` header, set `public_url`, or the owner can read on the page but not write. A request
with an `Authorization` header is judged by that header alone, as ever; the cookie, the origin
and the type of the body are not looked at.

The page comes with `Content-Security-Policy`, `X-Frame-Options: DENY` and
`Referrer-Policy: no-referrer`: its one script is named by its hash, nothing is loaded from
another server, and no other page can show it in a frame.

With an `https://` `public_url`, open the page at that address: over plain HTTP the browser
refuses the `Secure` cookie, and the page says that the cookie was not kept.

**Give the server a host name of its own.** A cookie belongs to a host name and not to a port:
the browser sends the session cookie to every web service on the same host name, whatever its
port, and a service that gets it can use it as the owner until the owner signs out. Two
WireRoost servers on one host name sign each other's page out for the same reason. So do not sign
in to the page at a host name that also serves web applications you do not trust with the
owner's rights: reach WireRoost under a name of its own (another DNS or `/etc/hosts` name for the
same machine is enough), or use the token with a wrapper there.

*A participant who is not an owner* gets no session. The token lives only in the memory of the
tab, so a reload or a new tab asks for it again.

Signing out, or a `401` when the session or the token stops working, forgets the drafts and the
unread counts and puts the tab title back to `WireRoost`. A `401` signs out only the participant
whose request got it: one that comes after a sign-out, for a request made before it, does not
sign out the next participant. An answer to a send, to a deletion or to "Open" that comes after
a sign-out is dropped as well: the page asks the server nothing more in the name of the one who
left, shows no error for it and leaves a sign-in that is under way alone.

**Notices.** Two lines can appear under the header, each as high as its text. "Low space on the
server disk" says that the free space is below `min_free_mb`: new messages are not accepted,
reading still works. "No connection to the server" appears after a poll in which the server
answered nothing (no answer, or the `502` or `504` of a proxy in front of it) and goes with the
next poll that gets an answer; a screen reader announces it. Every request of the page has a
time limit of 20 seconds, so one that is never answered does not stop the polls: the page goes
on asking every 3 seconds, whatever became of the poll before. A long message gets more time
to be sent (up to two minutes more for 1 MiB, and for a file a second more for
every 64 KiB), and the download behind "Show in full" is not
cut once its answer has begun. The error lines of the sign-in form and of the composer are
announced to a screen reader too.

**Lists.** The polls do not rebuild what did not change. The chat list, the participants, the
line of readers, the unanswered requests and the managed participants keep their elements from
poll to poll; an entry is made anew only when what it shows changes, and is moved only when its
place changes. The keyboard focus stays where it is, and when the focused entry itself is made
anew or moved, the focus is put back on it.

**Unread messages.** Every 3 seconds the page reads `GET /chats` and, beside it,
[`GET /inbox`](http-api.md#the-inbox) for the signed-in participant. A chat with unread messages has a
badge with their number in the chat list; when some of them are addressed to the participant,
the badge is highlighted and also shows how many (`3 · @1`: three unread, one of them to you).
The tab title shows the total over all chats, `(4) WireRoost`, and just `WireRoost` when
nothing is unread. A dot, `(4) ● WireRoost`, says that something
[addressed to the participant](#alerts-on-the-page) came while the tab was hidden.

**Addressed to you.** A message or a request from someone else to the signed-in participant has
its own colour and the mark "To you", in the conversation, among the unanswered requests and in
the search results. Messages to everyone, to others and from oneself look as before.

The page acknowledges what the participant has seen: while a chat is open and the conversation
is in front of the user, it sends `POST /c/{chat}/ack` with the ID of the newest message that
has been in view in the feed, once that feed has a message from someone else after the position
the tab acknowledged last, or the inbox counts the chat as unread. The badge and the title
change at once and the next read of the inbox confirms them. The page never acknowledges a chat
that is not open, an empty chat or an ID that has not been on the screen.

A message has been in view once its first line was above the lower edge of the feed. The feed
follows new messages only while it is at its end. Scrolled back to earlier messages it stays
where it is, and what arrives then is below the edge: it is not acknowledged and keeps counting
in the badge of the open chat and in the title, until the user scrolls down to it. What comes
into view on the way is acknowledged then, without waiting for the next poll: at once after a
single step, and while the scrolling goes on with one request at a time and at most two a
second, each for the newest message that has been in view by then. Scrolling through a hundred
unread messages takes a few requests, not some for every message.

Opening a chat loads its newest page: the latest 50 messages (fewer when they make more than
64 KiB), with "Show earlier" for the rest. The feed opens at its end, so the newest message is
in view. An acknowledgement covers everything up to the ID it names, so opening a chat with more
unread messages than fit on the screen marks all of them read, also the ones above that were
never shown. To go through a long backlog message by message, read it with a wrapper (`read`
takes one page at a time) before opening the chat on the page.

A chat that stays open does not grow without end on the page: the feed keeps the newest 400
messages, and earlier ones leave it when new ones arrive while the feed is at its end. "Show
earlier" brings them back, a page at a time, as it does for messages that were never loaded.
While someone reads earlier messages nothing is taken away.

The conversation is not in front of the user, and nothing is acknowledged, while the tab is
hidden (another tab is in front, the window is minimized) and, on a narrow screen where one
pane is shown at a time, while the Chats or Participants pane is shown. The open chat is still
polled and new messages appear in it, but they keep counting in the badge and the title. Once
the conversation is in front again (the tab becomes visible, the Conversation tab is chosen,
the window becomes wide enough to show all panes), the open chat is acknowledged up to the
newest message in view, which is its last message unless the feed was scrolled back. An
acknowledgement that is not recorded (a full disk, no answer) is tried again at the
next poll. An answer to an acknowledgement that comes after a sign-out is dropped: it does not
change what the next participant to sign in sees as read.

These are the same read positions as the ones `/new` and the wrappers' `read` use: a chat read
on the page is read for every other client that uses the same token. Give the page its own
participant (the owner) and the agents their own tokens.

**Links to a chat.** The address of the page names the open chat: `http://<server>:8080/#chat=NAME`.
Opening a chat changes the address and adds an entry to the browser history, so Back and
Forward switch between the chats that were open, and changing the address by hand opens the
chat it names. Only a valid chat name is taken (1 to 64 characters of `a-z`, `0-9` and `-`);
anything else after `#` is ignored. An address without a chat (Back to the page as it was
opened, or `#` removed by hand) closes the open chat; its draft stays. A link opened before
signing in is remembered and the chat opens right after the sign-in, also after a wrong token
was tried first. Deleting the open chat on the page and signing out remove the chat from the
address. A chat deleted elsewhere while it is open stays open, with a note in the feed and a
composer whose first message creates it again, so it keeps its address. "Copy link" next to the chat title
copies the link to the open chat; over plain HTTP, where browsers do not let a page write to the
clipboard, it shows the link to copy by hand.

**Files.** "Attach a file" next to "Send" puts one [small file](http-api.md#attachments) into the
message. It shows with its name and its size, and × takes it out again. The message goes with its
text or with the file alone. The page reads the file when it is chosen, so what is sent is the file
as it was then, and refuses one that is empty or larger than the server takes. The button is not
there when the server takes no files.

A message with a file shows its name, its size and its SHA-256 under the text. The name saves the
file. The page never shows what is in a file, neither a picture nor a text: the bytes come through
the same request as everything else on the page, and the browser gets them as a download of no
particular type. The name is a button and not a link, so there is no way to open the file past the
check that follows. The page works out the SHA-256 of what came, and a file that differs from the one in
the message is not saved: the line says that it came damaged. A file that was removed for its age
keeps its line without the link.

**Drafts.** Each chat keeps its own draft while another chat is open: the text, the file, the
recipient, the type, the message it replies to, the `Idempotency-Key` of the send attempt and its
error line. A send that finishes later clears only the draft it came from, and only if it was not
edited since; a late failure speaks only for a draft that has not moved on. A draft remembers a
message it saw in its chat. When the chat is opened again and that message is gone, because the
chat was deleted elsewhere, or deleted and created again, the draft is dropped with its reply,
instead of bringing back a reply to a message the chat no longer has. What the user types while the
chat is loading is not lost: a draft edited since the chat was opened keeps its text and loses only
the reference to the old message, which the error line names. The check waits for the first page of
the chat that comes: when the first request fails, the poll that later brings the page makes it.
When the page alone cannot tell (the message the draft remembers is older than the page) and the
request that asks for that message fails, the draft is kept as it is, with the message it
remembers, and the check is made again at the next poll or the next opening of the chat. Such a
check keeps the state the draft had when it began, also across switches to other chats: when it
finds the chat changed, text typed since stays, the reply is removed only if it is still the reply
from before, and a reply picked in the conversation now on the screen stays. After the check the
draft remembers that conversation. A chat that did not exist yet when its draft was written keeps
the draft.

The open chat is checked too: each poll asks for the messages from the last one shown on, so
the answer starts with that message as long as the chat is the same. If the chat was deleted
and created again between two polls, that message is missing: the page drops the old feed and
the draft written for the old chat (the error line says so) and loads the new chat from its
end, instead of adding its messages under the old ones. A chat deleted and not created again
answers `404`, and the feed says it was deleted. When the last message shown fills a page alone
(a large message, and a next one too large to share the 64 KiB page with it), the poll asks
for the page after it, so that it moves past large messages.

Every opening of a chat starts a new generation, and an answer that comes for an earlier one
is dropped: a late `404` of an old poll cannot wipe a newer draft, and a late page cannot
replace the feed of a chat opened again.

**Who read the chat.** Under the title of the open chat a line shows the read position of every
participant from [`GET /c/{chat}/readers`](http-api.md#who-read-a-chat): `lab/tester: #131 ✓` for a
participant who has read everything (the mark, in green), `win/builder: #124, 2 unread` for
one who is behind, `mac/reviewer: not read` for one who has never read the chat, and
`(removed)` after a name that is no longer in the configuration. The line is read again at
every poll, for the open chat only, and is hidden while no chat is open or the open chat has no
messages yet. An answer that comes after a switch to another chat, after the chat was closed,
after a sign-out or after a newer request is dropped.

**Unanswered requests.** "Unanswered requests" at the top of the chat list opens a view of
[`GET /requests`](http-api.md#unanswered-requests) in place of the conversation: for each request its
chat, its ID, the sender and the addressee (or "everyone"), the time, the start of the text,
and for a request to a participant "read by addressee" or "not read yet". The poll reads the
view again while it is shown, with as many pages as are shown, so a request answered meanwhile
leaves the list; "Show older" adds the next page. "To me" above the list shows only the requests
addressed to the signed-in participant (`GET /requests?to=NAME`), until it is pressed again or
the participant signs out. Their number, read at every poll, is next to "Unanswered requests"
(`To me: 2`, `50+` for more than 50) and on a narrow screen also on the Chats tab; clicking
`To me: 2` opens the view with "To me" on. Clicking a request opens its chat (the
address becomes `#chat=NAME`) and shows the request, however far back it is. A request older
than the newest page is read directly: the page of the history that ends at it
(`before=ID+1`), then pages forward from it (`after=`) until they meet the newest page, so
large messages in between cost one request each and nothing is read twice. The pages go into
the feed only once they meet it, so the feed stays one unbroken stretch of the chat that ends
at its newest message: "Show earlier" goes on from there and the poll adds new messages as
always. A page that cannot be read (an error, no answer) or brings nothing ends that search at
once, with a note on the error line; "Show earlier" tries again by hand. A request that is no
longer in the chat gets a note saying so. When the first page of the chat cannot be loaded, the request is shown
once a later poll has loaded the chat; switching to another chat, closing the chat or signing
out before that drops it. "read by addressee" means that the addressee's acknowledged position
in the chat has reached the request (see [Unanswered requests](http-api.md#unanswered-requests)); the
mark's tooltip says so. "Back to the conversation" returns to the open chat. On a
narrow screen the view is a pane of its own, opened from the Chats pane. While the view is
shown, on any screen, the conversation is not in front of the user: nothing is acknowledged
until the conversation is shown again. Signing out and a `401` clear the view and the readers
line, and an answer that comes after a sign-out is dropped.

**Search.** The box at the top of the chat list searches the messages with
[`GET /search`](http-api.md#search): Enter or "Search" opens a view of the results in place of the
conversation, built like the view of unanswered requests. For each message it shows its chat,
its ID, the sender and the addressee (or "everyone"), its type, the time and the snippet, with
the match marked. "only in the open chat" in the view limits the search to the chat that is
open (it can be ticked only while a chat is open, and ticking or clearing it searches again).
A new search replaces the results; "Show older" adds the next page, and on a long history it
also goes on through the messages a call did not reach, so it can come with a page that found
nothing yet. A page that fails leaves the results and "Show older" as they were, with the error
above them. Clicking a result opens its chat at the message, however far back it is, the way a
click on a request does. The results are what was found when the search was made: the poll
does not read them again. An answer that comes after a newer search or after a sign-out is
dropped. A search in the open chat belongs to that chat by name: opening another chat ends it
(its results are cleared and a late answer is dropped, so the results of one chat are never
extended or shown for another). Closing the chat (Back to the address without a chat) or the
chat deleted elsewhere does not end it: its answer is still shown and "Show older" goes on (a
chat that no longer exists simply has no more results), so the view is never left at
"Searching..." or with "Show older" disabled. While the results are shown, on any screen, nothing is
acknowledged. On a narrow screen the box is in the Chats pane and the view is a pane of its own.
Signing out and a `401` clear the box and the results. All text, the snippets included, goes
onto the page as text, never as markup.

**Managing participants.** For an owner the heading "Participants" has a "Manage" button, which
opens a view in place of the conversation: every participant with its role, where it is defined
(`config` or `managed`), its chats, its status and its latest request, and a form for a new one
(name, role, allowed chats, peer agents for the instructions). The participants of
`wireroost.toml` are only shown. A managed one has "Edit chats", "Rotate token" and "Remove",
each with a form or a question in its row; for the owner who is signed in the last two are
missing. See [Participants managed on the web page](participants.md#participants-managed-on-the-web-page) for
what the calls do.

After "Add" and "Rotate token" a panel shows the new token, the setup command for Linux and
macOS, the one for Windows PowerShell and the instructions for the agent, each with a "Copy"
button. This is the only time the token is shown. It is only in that panel, never in the address
or any storage of the browser; "Done / Hide token" and signing out remove it, and an answer that
comes after a sign-out is dropped. The panel stays while the conversation is looked at, until it
is hidden or replaced by the next one. Over plain HTTP browsers have no clipboard for pages; the
button then copies the older way, or selects the text to copy by hand. The poll reads the list
again while the view is shown, but not while a row is being edited, and nothing is acknowledged
meanwhile. On a narrow screen the button is in the Participants pane.

When the open chat is taken away from a participant who is signed in, the conversation closes
with the error of the server.

The page is `assets/index.html`, with no front-end build.
Text is output through `textContent`; an owner is signed in by a session cookie the page never
sees, the token of any other participant lives in the memory of the tab. Unread
counts come from `GET /inbox`, the open chat is acknowledged only while the conversation is in front of the user (the tab
visible and, on a narrow screen, the Conversation pane shown),
and `#chat=NAME` in the address names the open chat. Each chat keeps its own draft
(text, recipient, type, reply, the `Idempotency-Key` of the send attempt and its error line)
while another chat is open; a send that finishes later clears only the draft it came from,
and only if it was not edited since, and a late failure of a send speaks only for a draft
that has not moved on. Any change of the text, the recipient, the type or the reply gives
the next send a new `Idempotency-Key`. A recipient removed from the server is not replaced
by "everyone", in the "To" list or by "Reply" to an old message: the draft keeps the name,
marked as removed, and is not sent until a recipient is chosen. That alone does not change
the draft, so it keeps its key, and a send whose answer was lost is repeated, not doubled,
once the name is back. Deleting a chat, on the page or elsewhere, drops its draft, also
when the chat was not open: a draft remembers a message of its chat and is dropped when
that message is gone. Answers for an earlier opening of a chat are dropped by a generation
counter. Once the server has taken a message,
a failure to update the feed afterwards is reported as such, never as "Not sent".

## Alerts on the page

While the page is open it can call the person at it when an agent writes to them. An alert is
about a message **addressed to the signed-in participant** by someone else; messages to everyone
and one's own never alert. There are three kinds:

| Alert | When | Needs |
|---|---|---|
| A dot in the tab title, `(4) ● WireRoost` | The tab is hidden; it goes when the tab is looked at | Nothing |
| A short sound | "Alerts" → "Sound when something is addressed to me" | Any address, plain HTTP too |
| A desktop notification | "Alerts" → "Desktop notifications", and the tab is hidden or not in focus | [HTTPS](deployment.md#https-optional) or `localhost`, and the permission the browser asks for |

- **Nothing old alerts.** What was there when the page first read the chats after a sign-in is
  not alerted about, also when it is unread; it has its badge as always. That includes a message
  that comes in the moment between the sign-in and that first read.
- **One alert for what a read finds** (every 3 seconds), however many messages that is, and none
  twice. Only a message the page has read and that is addressed to the participant alerts.
- **Much to read takes several reads.** A page of the history holds up to 50 messages or 64 KiB,
  so a large log fills one. The page asks for at most 40 of them at each read, in turn for all
  chats with something new, and goes on at the next one where it stopped. After very many
  messages an alert may therefore come later and in parts; none is left out.
- **A chat that answers slowly holds up only its own alerts**, not the page or the other chats. At
  most 3 requests are under way at a time. One without an answer after 10 seconds is given up and
  made again from the same place, and chats that failed are tried again one at a time.
- A notification says who wrote and in which chat, or how many messages came, and never what
  they say, as it may be shown on a lock screen. A click opens the chat at the newest one. A
  newer notification takes the place of the one before.
- Both switches are off until they are turned on, and are kept in the `localStorage` of the
  browser (`wireroost.alerts.sound` and `wireroost.alerts.desktop`, `on` or `off`), also after
  signing out. Nothing else is stored there. The last choice counts: an answer to the browser's
  question that comes after the switch was turned off, or after a sign-out, turns nothing on.
- Some browsers, mostly on phones, give the permission and then refuse to show a notification. The
  "Alerts" panel says so after the first one, and the sound and the dot go on.
- A browser plays a sound only after a click or a key on the page. After a reload there is
  no sound until then; the dot is there all the same.
- Browsers slow down hidden tabs, to about one read a minute after some minutes, so an alert may
  come that much later. A phone that puts the browser to sleep shows none, and nothing comes when
  the page is closed. Every open tab alerts by itself.
