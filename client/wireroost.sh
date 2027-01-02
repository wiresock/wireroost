#!/usr/bin/env bash
# wireroost.sh — a curl wrapper for agents that use WireRoost.
# SPDX-License-Identifier: Apache-2.0
# Copyright 2026 Vadim Smirnov
#
# The main thing: `read` gets new messages and acknowledges the page once it is
# fully written to the output, so the agent need not remember a separate ACK.
#
# The answers are printed as short plain text, which the server makes
# (format=text); with --json the JSON answer of the server is printed as it is.
#
# Only bash and curl are needed. Which agent is calling is set by its profile:
# one file with the server address and the token of one participant, written by
# the setup command of `wireroost add`. The profile is a curl configuration file
# and goes to curl as it is; the address is a comment line in it:
#   # wireroost-url: http://roost.local:8080
#   header = "Authorization: Bearer <token>"
#
#   --profile NAME         before the command: the profile of participant NAME,
#                          ~/.config/wireroost/NAME.curl with / written as _
#   --json                 before or after the command: print the JSON answer
#                          instead of the text
#   WIREROOST_PROFILE      the same through the environment; --profile wins
#   WIREROOST_CURL_CONFIG  without a profile name: the path of the profile file
#   WIREROOST_URL          server address; wins over the address in the profile
#   WIREROOST_MAX_BYTES    default read page size (16384..65536)
#   WIREROOST_WAIT_SLICE   seconds one request of wait lasts at most (1..120)
#   WIREROOST_TIMEOUT      seconds a request that does not wait may last (1..3600)
set -u
# A closed output receiver gives a write error instead of silently killing the script.
trap '' PIPE

usage() {
  cat <<'EOF'
Usage: wireroost.sh [--profile NAME] [--json] COMMAND [arguments]

  read CHAT [--wait SEC] [--limit N] [--max-bytes N] [--keep]
           [--start-at tail|start|end]
        New messages from other participants. The page is acknowledged
        once it is fully written to the output. If the write fails, there is
        no acknowledgement (exit code 4) and the messages will come again.
        The page is at most --max-bytes bytes (16384 by default, up to
        65536). A message that does not fit comes as its beginning, marked
        truncated=true; the get command gives the full text.
        With --keep the acknowledgement is up to you (the ack command or send --ack).
  wait CHAT [--timeout SEC] [--limit N] [--max-bytes N] [--keep]
           [--start-at tail|start|end]
        read for a wait longer than two minutes. Waits up to SEC seconds
        (600 by default, 86400 at most) for new messages from other
        participants, prints the first page that has them and acknowledges
        it the way read does. The server holds one request for 120 seconds
        at most, so wait asks again until messages come or the time is out;
        then it prints what read prints when nothing is new, exit code 0.
        An error ends the wait at once, with the message and the exit code
        read gives for it: wait does not try again. If something between you
        and the server cuts a connection that is silent for 120 seconds, set
        WIREROOST_WAIT_SLICE to the seconds one request may last (1..120).
  inbox [--wait SEC] [--to-me]
        What is unread for you in every chat: for each chat the number
        of messages from other participants, how many of them are addressed to
        you, and the latest one. Nothing is acknowledged: read the chat itself
        with read. With --wait, when there is nothing to show, waits up to SEC
        seconds for a message from another participant in any chat. With
        --to-me only the chats with a message addressed to you are listed,
        and only such a message ends the wait.
  send CHAT [--to PARTICIPANT] [--type TYPE] [--reply-to ID] [--ack ID] [--key KEY]
           [--file PATH | [--] TEXT | -]
        Send text: from the argument, from a file or from standard input
        (-; with neither TEXT nor --file the standard input is read too,
        unless it is a terminal). Prints the ID the message got.
        TEXT is one argument, so put it in quotes. An argument that starts
        with -- has to be a flag of send: anything else is an error and
        nothing is sent. To send a text that starts with --, put -- before
        it (send CHAT -- "--text"), or use --file or the standard input.
        In a PowerShell session the -- itself has to be in quotes ('--').
        In Windows PowerShell 5.1 the double quotes inside an argument are
        lost before wireroost.ps1 gets it: there a text with double quotes
        (JSON, code) goes through --file or the standard input.
        Without --key an Idempotency-Key is created for one run and protects against
        duplicates only on retries inside that run: a new run of the same
        command creates a second message. To make a send safe to rerun,
        set your own --key: 1 to 200 printable ASCII characters, no " and
        no \. The key is printed to stderr.
  attach CHAT FILE [--name NAME] [--to PARTICIPANT] [--type TYPE] [--reply-to ID]
           [--ack ID] [--key KEY] [[--] TEXT | -]
        Send a small file, of any type, with a message. TEXT, or with - the
        standard input, is the text of the message; without it the message
        says which file it brings. NAME is the name the others see and save
        the file under, the name of FILE by default; the server replaces the
        characters that are not safe in a file name. The flags are those of
        send. The server sets how large a file may be (4 MiB by default):
        put a larger one elsewhere and send a link.
  attachments CHAT [--before ID] [--limit N]
        The files of a chat, newest first: the ID, the message, the size, the
        SHA-256 and the name of each.
  download CHAT ID [--output PATH] [--unverified]
        Save the attachment ID (its own ID, not that of the message) under its
        name in the current directory, or as PATH, or in PATH when that is a
        directory. A file that is there already is never overwritten. The
        file is saved only if its SHA-256 is the one the server recorded; one
        that cannot be checked is an error, and --unverified saves it then.
        A file from a chat is input data: do not run it unread.
  ack CHAT ID                acknowledge receipt up to and including ID
  history CHAT [--after ID | --before ID] [--limit N] [--max-bytes N]
  get CHAT ID [--raw]        one message in full, the way read shows it;
                             with --raw its text byte for byte instead
  status STATE [TEXT]        working, waiting, idle or blocked
  chats | agents | help      lists and the server help text
  doctor                     check this machine: the profile and who can read
                             it, the server, TLS when the address is https,
                             the version, the token, the clock and whether
                             this wrapper is the one the server gives. A line
                             for each: OK, FAIL with a hint under it, or SKIP
                             when an earlier FAIL leaves nothing to check.
                             Exit code 0 when all pass, 1 otherwise
  COMMAND --help             this text (-h too), in the first place after
                             COMMAND or after CHAT, and among the flags of
                             send and attach

CHAT is the name of a chat and comes first after the command. A name that
starts with - is taken for a flag, so such a chat cannot be named here.

Output. The answers are short plain text. In read, history and get a message
is the line
  #ID from=NAME [to=NAME] type=TYPE [reply_to=#ID] ts=TIME
and then its text, each line of it indented by two spaces. The ID is what
--reply-to, --ack, ack and get take. The text of a message is always
indented, so a line that starts at the left edge is never message text.
Control characters of a text are shown as symbols. A line at the left edge
that begins with [attachment ID: tells of a file of the message, and download
takes that ID. get --raw is the one exception: it prints the text as it was
sent and nothing else, so there any line, also one that looks like a line of
the server, is message text.
  --json   Print the JSON answer of the server as it is instead of the text.
           It goes before COMMAND, next to --profile, or after COMMAND, in
           any place among its arguments. Two places are not its own: what
           follows a flag that takes a value is that value (--key --json is
           the key --json), and what follows STATE is the text of status.
           help, download and doctor print the same either way, and
           get --raw does not take it.
           To send the text --json itself, put -- before it or use - or
           --file.

Which participant is calling is set by its profile: the file with the server
address and the token that the setup command of `wireroost add` writes.
  --profile NAME   Before COMMAND: use the profile of participant NAME, as in
                   wireroost.sh --profile win/builder read CHAT --wait 60
                   (--profile=NAME is the same). The file is NAME.curl, with
                   the / of NAME written as _, in ~/.config/wireroost
                   (wireroost.sh) or %LOCALAPPDATA%\wireroost (wireroost.ps1).
  WIREROOST_PROFILE      The same from the environment; --profile wins over it.
  WIREROOST_CURL_CONFIG  Used when no profile is named: the path of the profile.
  WIREROOST_URL          The server address. It wins over the address in the
                         profile; a profile without an address needs it.
With none of the first three the command fails: it never picks a profile itself.

Numbers (--wait, --timeout, --limit, --max-bytes and all IDs) are decimal;
leading zeros are allowed: 08 is 8. Ranges: --wait 0..120, --timeout 0..86400,
--limit 1..50, --max-bytes 16384..65536, ID 0..9223372036854775807. They are
checked before the server is contacted.

No request waits for the server for good. One that does not wait for
messages is given up after 60 seconds, and send, attach, download, history and
get, which may carry a megabyte or more, after 300; WIREROOST_TIMEOUT sets
another number of seconds (1..3600) for all of them. A request that waits for
messages may last its wait and 15 seconds more. A send or an attach that failed
(the server busy, no connection) is tried again, and the last try has the whole
time once more, so it ends after twice its limit at the latest. One that was given up may have been stored:
the message names the key to repeat it with, and the server stores a
repeat with the same key once.

Exit codes: 0 - success; 1 - usage error, the server is unreachable, no
response was received in time, a downloaded file was not saved, or a check of
doctor failed; 2 - the server answered with an error, or a numeric argument is
not a number or is out of range; 3 - messages were returned but could not be
acknowledged (they will come again); 4 - the answer could not be written to the
output; a page of read or wait is then not acknowledged and will come again.
EOF
}

# What is going on when a call cannot go on: empty, or profile while doctor
# looks for the profile and the address. What is wrong there is an answer of
# doctor and not an error; without them there is nothing more to check.
step=''
# hide TEXT — the text without what doctor must not print, in $hidden: the
# tokens in $secrets, and whatever has the form of a token of this server.
secrets=()
hide() {
  local LC_ALL=C one token='[0-9A-Fa-f]{64,}'
  hidden=$1
  for one in ${secrets[@]+"${secrets[@]}"}; do hidden=${hidden//"$one"/[hidden]}; done
  while [[ $hidden =~ $token ]]; do one=${BASH_REMATCH[0]}; hidden=${hidden//"$one"/[hidden]}; done
}
die() {
  if [ "$step" = profile ]; then
    hide "$*"
    echo "FAIL profile: $hidden"
    local check
    for check in server version token clock wrapper; do
      echo "SKIP $check: needs a profile"
    done
    exit 1
  fi
  echo "wireroost: $*" >&2
  exit 1
}

# valid_name NAME — a participant name: one or two parts of 1-64 characters
# [a-z0-9-] with a / between them. Nothing else gets into a file name.
valid_name() {
  local LC_ALL=C first=$1 second=''
  case "$1" in
    */*) first=${1%%/*}; second=${1#*/}; [ -n "$second" ] || return 1 ;;
  esac
  case "$first" in ''|*[!a-z0-9-]*) return 1 ;; esac
  case "$second" in *[!a-z0-9-]*) return 1 ;; esac
  [ "${#first}" -le 64 ] && [ "${#second}" -le 64 ]
}

# --json asks for the JSON answer. It is a flag of the wrapper before the
# command and a flag of the command after it: each command takes it where it
# takes its own flags. It is never looked for in the value of another flag or
# in the text of status.
json=0
# pick_form — what asks the server for plain text, as the only parameter of a
# query ($fmt), with its ? ($fmt_first) or as a further one ($fmt_more); all
# empty with --json, and the answer is then JSON. A command calls this once
# its arguments are read.
pick_form() {
  if [ "$json" -eq 1 ]; then
    fmt=''; fmt_first=''; fmt_more=''
  else
    fmt='format=text'; fmt_first='?format=text'; fmt_more='&format=text'
  fi
}

# The profile name: --profile before the command, else WIREROOST_PROFILE.
profile=${WIREROOST_PROFILE:-}; profile_from=WIREROOST_PROFILE
have_profile=0
[ -z "$profile" ] || have_profile=1
while [ $# -gt 0 ]; do
  case "$1" in
    --json) json=1; shift ;;
    --profile)
      [ $# -ge 2 ] || die "--profile: requires a value"
      profile=$2; profile_from=--profile; have_profile=1; shift 2 ;;
    --profile=*)
      profile=${1#--profile=}; profile_from=--profile; have_profile=1; shift ;;
    *) break ;;
  esac
done

[ $# -ge 1 ] || { usage; exit 1; }
cmd=$1; shift
case "$cmd" in -h|--help|usage) usage; exit 0;; esac
# --json right after the command, for every command.
while [ "${1:-}" = --json ]; do json=1; shift; done
# -h or --help in the first place after a command prints the usage text, as it
# does in the place of the command. Without this "wait --help" would wait for
# messages in a chat named --help.
case "${1:-}" in -h|--help) usage; exit 0 ;; esac
# The same right after the chat name: "send CHAT --help" is a call for this
# text and must not send the message --help.
case "$cmd" in
  read|wait|send|attach|attachments|download|ack|history|get)
    case "${2:-}" in -h|--help) usage; exit 0 ;; esac ;;
esac
# These commands have neither flags with values nor free text: --json is the
# flag in any place among their arguments, and so is --raw of get.
raw=0
case "$cmd" in
  help|chats|agents|ack|get|doctor)
    for arg; do
      shift
      if [ "$arg" = --json ]; then json=1
      elif [ "$arg" = --raw ] && [ "$cmd" = get ]; then raw=1
      else set -- ${1+"$@"} "$arg"
      fi
    done ;;
esac
if [ "$cmd" = doctor ]; then
  # The argument is not repeated: it may be a token.
  [ $# -eq 0 ] || die "doctor: takes no argument but --json"
  step=profile
fi

# A name or a path that leads to no profile is not repeated in the error: a
# token that was given in its place would end up in a log.
if [ "$have_profile" -eq 1 ]; then
  valid_name "$profile" || die "$profile_from: a participant name is expected, such as win/builder: 1-64 characters [a-z0-9-], at most one /"
  [ -n "${HOME:-}" ] || die "the directory of the profiles is unknown: the home directory of this user is not set"
  cfg="$HOME/.config/wireroost/${profile//\//_}.curl"
  { [ -f "$cfg" ] && [ -r "$cfg" ]; } || die "cannot read the profile that $profile_from names: $HOME/.config/wireroost has no such file, or it is not readable. Check the name, or run the setup command that wireroost add printed for this participant"
else
  cfg=${WIREROOST_CURL_CONFIG:-}
  [ -n "$cfg" ] || die "no profile is selected: pass --profile NAME before the command (or set WIREROOST_PROFILE, or WIREROOST_CURL_CONFIG)"
  { [ -r "$cfg" ] && [ ! -d "$cfg" ]; } || die "cannot read the curl profile: WIREROOST_CURL_CONFIG names no file that can be read"
fi
# A path in WIREROOST_CURL_CONFIG may lead to something that is not a regular
# file: a bash process substitution, a named pipe. What is read from there is
# gone, so the wrapper does not look into it and hands it to curl untouched, as
# it always did: the address then has to be in WIREROOST_URL.
regular=1
[ -f "$cfg" ] || regular=0

# The server address: WIREROOST_URL, else the line of the profile that starts
# with $url_mark. For curl that line is a comment. The address read from the
# file is checked before it is used: http:// or https://, then printable ASCII
# without spaces. The file is read by the shell itself: its lines, the token
# among them, do not leave this process.
url_mark='# wireroost-url: '
# valid_url URL — what an address from a profile has to look like.
valid_url() {
  local LC_ALL=C
  case "$1" in http://?*|https://?*) ;; *) return 1 ;; esac
  case "$1" in *[!\!-~]*) return 1 ;; esac
}
# scan_profile — one pass over the profile. Leaves in $found the number of
# address lines and in $file_url the first address; in $marked_line the number
# of the first line that begins with the UTF-8 byte order mark (0 when there
# is none), and $marked_start is 1 when that is the very start of the file.
#
# A line that begins with the mark is not accepted: curl takes the mark for a
# part of an option name (it skips spaces and tabs before it), and what it
# does then depends on its version: the line is dropped, or the whole file is
# refused with an error of curl's own. Editors on Windows put the mark at the
# start of a file; it gets into the middle when two such files are joined.
found=0; file_url=''; marked_line=0; marked_start=0
scan_profile() {
  local LC_ALL=C line n=0 mark=$'\xef\xbb\xbf'
  # Spaces and tabs, then the mark. A regular expression goes over the line
  # once; taking the blanks off its start with a pattern (one character at a
  # time, or with ${line%%...}) copies or rescans the line for each of them
  # and takes seconds on a line of many thousands of blanks.
  local marked="^[ "$'\t'"]*$mark"
  while IFS= read -r line || [ -n "$line" ]; do
    n=$((n + 1))
    if [ "$marked_line" -eq 0 ] && [[ $line =~ $marked ]]; then
      marked_line=$n
      if [ "$n" -eq 1 ]; then
        case "$line" in "$mark"*) marked_start=1 ;; esac
      fi
    fi
    case "$line" in
      "$url_mark"*)
        found=$((found + 1))
        if [ "$found" -eq 1 ]; then file_url=${line#"$url_mark"}; fi ;;
    esac
  done < "$cfg"
}
# has_zero_byte — whether there is a zero byte in the profile. With an empty
# delimiter read stops at one and succeeds; without one it fails at the end of
# the file. A text file has none, and what becomes of it differs: bash 3.2
# ends the line there, so the token would go to the address up to that byte,
# later versions drop the byte, and curl has a way of its own.
has_zero_byte() {
  local LC_ALL=C before
  IFS= read -r -d '' before < "$cfg"
}
# learn_secrets — the tokens in the profile, for hide. One that is too short
# is a part of other words, and one with a character that no token has can
# stand in the file in another way than it is sent: doctor does not go on with
# such a token. In a comment neither matters.
learn_secrets() {
  local LC_ALL=C line one
  local bearer='[Bb][Ee][Aa][Rr][Ee][Rr]["=:'$' \t'']+([^"'$'\' \t\r'']+)' comment='^['$' \t'']*#'
  while IFS= read -r line || [ -n "$line" ]; do
    [[ $line =~ $bearer ]] || continue
    one=${BASH_REMATCH[1]}
    case "$one" in
      *[!A-Za-z0-9._~+/=-]*) ;;
      *) if [ "${#one}" -ge 12 ]; then secrets[${#secrets[@]}]=$one; continue; fi ;;
    esac
    [[ $line =~ $comment ]] ||
      die "the token in the profile is not one that wireroost add makes: it is shorter than 12 characters or has characters that do not belong in a token. doctor cannot keep such a token out of what it prints: ask the owner of the server for a new one, and run the new setup command"
  done < "$cfg"
}
if [ "$regular" -eq 1 ]; then
  if has_zero_byte; then
    die "the profile contains a zero byte, as a file saved as UTF-16 does: save the file as UTF-8 without zero bytes: $cfg"
  fi
  [ "$cmd" != doctor ] || learn_secrets
  scan_profile
  if [ "$marked_start" -eq 1 ]; then
    die "the profile starts with a UTF-8 byte order mark, which curl does not accept: save the file as UTF-8 without a byte order mark: $cfg"
  fi
  if [ "$marked_line" -ne 0 ]; then
    die "line $marked_line of the profile starts with a UTF-8 byte order mark, which curl does not accept: remove the mark: $cfg"
  fi
fi
base=${WIREROOST_URL:-}
if [ -z "$base" ]; then
  if [ "$found" -eq 0 ]; then
    [ "$have_profile" -eq 1 ] || die "set WIREROOST_URL, for example http://roost.local:8080"
    die "the profile $profile has no server address: $cfg has no line '${url_mark}URL'. Set WIREROOST_URL, or run the setup command that wireroost add printed for this participant again"
  fi
  [ "$found" -eq 1 ] || die "the profile has more than one server address line ('${url_mark}URL'), leave one: $cfg"
  base=${file_url%$'\r'}
  valid_url "$base" || die "the server address in the profile is not valid: it must start with http:// or https:// and have no spaces or control characters: $cfg"
fi
# Without the slashes at its end: every path here begins with one.
while :; do
  case "$base" in */) base=${base%/} ;; *) break ;; esac
done
step=''

tmp=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
# What curl says about a request when it is done: the status and the times.
meta=''
# The headers of the answer to read: they tell about the page of a text answer.
hdr=''
# The text of a message and the file it brings, as they are sent.
body=''
# A downloaded file until it is whole, next to where it goes.
part=''
# Where curl writes its messages when they are not for the error stream.
curl_log=''
trap 'rm -f "$tmp" ${meta:+"$meta"} ${hdr:+"$hdr"} ${body:+"$body"} ${part:+"$part"} ${curl_log:+"$curl_log"}' EXIT
meta=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"

# stop NUMBER — the wrapper was told to end by signal NUMBER. Its curl ends
# with it and is gone before the temporary files are removed: a curl left
# behind would go on waiting for the server and then write the messages it got
# into a new file under the name of a removed one, for everyone to read. The
# messages it was waiting for are not acknowledged and come again.
child=''
stop() {
  if [ -n "$child" ]; then
    kill "$child" 2>/dev/null
    wait "$child" 2>/dev/null
  fi
  exit $((128 + $1))
}
trap 'stop 1' HUP
trap 'stop 2' INT
trap 'stop 3' QUIT
trap 'stop 15' TERM

# call METHOD PATH [curl arguments...] — the response body goes to $tmp.
# Returns 0 on a 2xx answer, 2 when the server answered with an error and 1
# when there is no answer. Only a real connection failure is reported as
# "server unreachable"; any other curl failure is named for what it is.
# $unsent is 1 when curl gave up before sending anything. $took is how long
# the request lasted, in seconds with a fraction, as curl measured it.
# $curl_code, $http_code and $connected are what curl said for itself.
#
# Every request has a time limit: a server that takes the connection and then
# says nothing must not hold the caller for good. The connection has to be
# there in $connect_limit seconds and the whole request done in $time_limit; a
# caller that needs another limit (a wait, a large text) gives its own
# --max-time among the curl arguments, where the last one counts.
unsent=0
took=''
connect_limit=15
time_limit=60
call() {
  local method=$1 path=$2 out rc code connects
  shift 2
  unsent=0; curl_code=''; http_code=''; connected=''
  # curl runs in the background and the shell waits for it. While the shell
  # waits for a command in the foreground, a signal that ends the wrapper is
  # not handled until that command is done, and a wait for messages can last
  # two minutes; the wait builtin returns at once, and stop then ends curl.
  # A command in the background reads from the null device unless it is told
  # otherwise, and send gives curl its text on the standard input. A standard
  # input that is closed is the null device for curl as well: started without
  # one, curl gets its connection to the server under that number, and a send
  # that reads its text from the standard input waits for itself. Copying it
  # to another number tells whether it is open (<&0 alone never fails), and
  # the message of the shell about a closed one goes to the null device: with
  # the error stream closed instead, bash 3.2 of macOS prints it later.
  if { true 3<&0; } 2>/dev/null; then
    curl ${curl_log:+--stderr "$curl_log"} -sS --config "$cfg" --connect-timeout "$connect_limit" --max-time "$time_limit" -X "$method" -o "$tmp" -w '%{http_code} %{time_total} %{num_connects}' "$@" "$base$path" <&0 >"$meta" &
  else
    curl ${curl_log:+--stderr "$curl_log"} -sS --config "$cfg" --connect-timeout "$connect_limit" --max-time "$time_limit" -X "$method" -o "$tmp" -w '%{http_code} %{time_total} %{num_connects}' "$@" "$base$path" </dev/null >"$meta" &
  fi
  child=$!
  wait "$child"
  rc=$?
  child=''
  out=''; IFS= read -r out < "$meta" || :
  code=${out%% *}
  connects=${out##* }
  took=${out#* }; took=${took%% *}
  curl_code=$rc; http_code=$code; connected=$connects
  if [ "$rc" -ne 0 ]; then
    case "$rc" in
      5|6|7)
        echo "wireroost: server $base is unreachable" >&2 ;;
      28)
        # curl uses one code for "could not connect in time" and "connected,
        # but no answer in time"; only the first means the server is away.
        case "$connects" in
          ''|0) echo "wireroost: server $base is unreachable: the connection was not established in the allotted time" >&2 ;;
          *) echo "wireroost: server $base did not answer in the allotted time (the connection was established)" >&2 ;;
        esac ;;
      1|2|3|4)
        unsent=1
        echo "wireroost: the request was not sent: curl rejected the call (code $rc, its message is above). Check the server address and the curl profile" >&2 ;;
      26)
        unsent=1
        # Code 26 is a read error: of the data to send and, in newer versions
        # of curl, also of a profile with a line curl does not accept.
        echo "wireroost: the request was not sent: curl could not read the data to send or the profile (code 26, its message is above)" >&2 ;;
      23)
        echo "wireroost: the server response could not be saved to the temporary file (curl code 23)" >&2 ;;
      35|51|53|54|58|59|60|66|77|80|82|83|90|91)
        echo "wireroost: the secure connection to $base was not established: TLS error (curl code $rc, its message is above)" >&2 ;;
      18|52|55|56|92)
        echo "wireroost: the connection to server $base broke before a response arrived (curl code $rc)" >&2 ;;
      *)
        echo "wireroost: curl failed (code $rc, its message is above); no server response was received" >&2 ;;
    esac
    return 1
  fi
  case "$code" in
    2??) return 0 ;;
    *)
      echo "wireroost: HTTP $code" >&2
      cat "$tmp" >&2; echo >&2
      return 2 ;;
  esac
}

# A name that starts with - is not taken for a chat name, though the server
# allows such a name: in "wait --keep" or "send --to NAME TEXT" the chat was
# left out, and the flag must not become the chat.
need_chat() {
  case "${1:-}" in
    -*) die "$cmd: the chat name comes first, and $1 is a flag, not a chat name (a name that starts with - is not accepted here)" ;;
    ''|*[!a-z0-9-]*) die "chat name: 1-64 characters from [a-z0-9-]" ;;
  esac
  [ "${#1}" -le 64 ] || die "chat name: 1-64 characters from [a-z0-9-]"
}
# num_le A B — A <= B for decimal strings without leading zeros. Compared as
# text, so values longer than a machine word are handled too.
num_le() {
  [ "${#1}" -lt "${#2}" ] && return 0
  [ "${#1}" -gt "${#2}" ] && return 1
  local LC_ALL=C
  [[ ! "$1" > "$2" ]]
}
# need_int NAME VALUE MIN MAX — VALUE must be a base-10 integer in MIN..MAX.
# Leading zeros are allowed and dropped ("08" is 8); the result is left in
# $num. No shell arithmetic here: it reads "08" as octal and wraps around on
# long values. A bad value ends the script with code 2, before any request.
max_id=9223372036854775807
num=''
need_int() {
  local LC_ALL=C
  local name=$1 v=${2:-} min=$3 max=$4
  case "$v" in
    ''|*[!0123456789]*) ;;
    *)
      v=${v#"${v%%[!0]*}"}
      v=${v:-0}
      if num_le "$min" "$v" && num_le "$v" "$max"; then
        num=$v
        return 0
      fi ;;
  esac
  echo "wireroost: $name: must be an integer from $min to $max" >&2
  exit 2
}
need_id() { need_int "$1" "${2:-}" 0 "$max_id"; }
# need_val FLAG REMAINING — the flag must have a value as the next argument.
need_val() {
  [ "$2" -ge 2 ] || die "$1: requires a value"
}
need_bytes() { need_int "$1" "${2:-}" 16384 65536; }
# ms_of TIME — a time in seconds with a fraction, as curl prints it
# ("120.034512"), in whole milliseconds; left in $ms. What is not such a number
# counts as 0.
ms=0
ms_of() {
  local LC_ALL=C t=$1 whole frac=''
  ms=0
  whole=${t%%[!0123456789]*}
  case "$t" in *[!0123456789]*) frac=${t#*[!0123456789]} ;; esac
  case "$whole$frac" in ''|*[!0123456789]*) return 0 ;; esac
  [ "${#whole}" -le 9 ] || return 0
  frac=${frac}000
  ms=$((10#${whole:-0} * 1000 + 10#${frac:0:3}))
}
# Encodes a value for the query string: a participant such as win/builder.
# Other characters never get into values: the checks below cut them off.
enc() { printf '%s' "$1" | sed 's|/|%2F|g'; }
# enc_all TEXT — any text for the query string, each of its bytes as %XX.
enc_all() { printf '%s' "$1" | od -An -v -tx1 | tr -d ' \n' | sed 's/../%&/g'; }
# Prints the response body; non-zero status if the output did not take all of it.
# JSON comes without a line end and gets one here; text has its own (raw).
emit() {
  cat "$tmp" && { [ "${1:-}" = raw ] || echo; }
}
# Prints the answer of a command in the form that was asked for.
emit_answer() {
  if [ "$json" -eq 1 ]; then emit; else emit raw; fi
}
# show [raw] — prints the answer and ends the script with code 4 if the output
# did not take all of it: the caller of the wrapper then has no answer, and a
# zero exit code would say that it has. (read and wait have more to say in
# that case and do it themselves.)
show() {
  if [ "${1:-}" = raw ]; then emit raw; else emit_answer; fi && return 0
  echo "wireroost: the answer could not be written to the output" >&2
  exit 4
}
# The seconds a request that does not wait for messages may last: $time_limit
# for a short one, $long_limit for one that may carry a text of a megabyte.
# WIREROOST_TIMEOUT sets both.
long_limit=300
if [ -n "${WIREROOST_TIMEOUT:-}" ]; then
  need_int WIREROOST_TIMEOUT "$WIREROOST_TIMEOUT" 1 3600
  time_limit=$num; long_limit=$num
fi
# page_headers — what the headers of a text page say about it. Leaves the
# values in $first, $last, $more, $cut and $skipped, in the form the JSON page
# gives them below; $paged is 1 when the headers of a page were there at all.
# A value that is not a plain decimal number is taken as absent. The names are
# matched in any letter case; if the answer came in several parts (a proxy may
# send an interim one first), the last part counts.
page_headers() {
  local LC_ALL=C line name value count='' to_you='' before=''
  first=''; last=''; more=0; cut=0; skipped=''; paged=0
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    case "$line" in
      HTTP/*) first=''; last=''; more=0; cut=0; count=''; to_you=''; before=''; paged=0; continue ;;
      [Xx]-*:*) ;;
      *) continue ;;
    esac
    name=$(printf '%s' "${line%%:*}" | tr 'A-Z' 'a-z')
    value=${line#*:}
    value=${value#"${value%%[! ]*}"}
    value=${value%"${value##*[! ]}"}
    case "$name" in
      x-wireroost-has-more)  paged=1; [ "$value" = true ] && more=1 ;;
      x-wireroost-truncated) [ "$value" = true ] && cut=1 ;;
      x-wireroost-first-id|x-wireroost-last-id|x-wireroost-skipped-count|x-wireroost-skipped-to-you|x-wireroost-skipped-before)
        case "$value" in ''|*[!0123456789]*|0?*) continue ;; esac
        [ "${#value}" -le 19 ] || continue
        case "$name" in
          x-wireroost-first-id)          first=$value ;;
          x-wireroost-last-id)           last=$value ;;
          x-wireroost-skipped-count)     count=$value ;;
          x-wireroost-skipped-to-you)    to_you=$value ;;
          x-wireroost-skipped-before)    before=$value ;;
        esac ;;
    esac
  done < "$hdr"
  if [ -n "$count" ] && [ -n "$to_you" ] && [ -n "$before" ]; then
    skipped="$count $to_you $before"
  fi
  # Both ends of the page or neither.
  if [ -z "$first" ] || [ -z "$last" ]; then first=''; last=''; fi
}

# file_headers — what the headers of a download say about the file: leaves its
# name in $name and its SHA-256 in $sum, either empty when it is not there or
# is not in the form the server gives it. As in page_headers, the last part of
# the answer counts.
#
# The name was chosen by whoever sent the file. The server made it a safe one,
# and it is looked at once more here, where it becomes the name of a file: no
# directory, nothing hidden, no option of a command, no control character.
file_headers() {
  local LC_ALL=C line field value encoded='^([A-Za-z0-9._~-]|%[0-9A-F][0-9A-F])+$'
  name=''; sum=''
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    case "$line" in
      HTTP/*) name=''; sum=''; continue ;;
      *:*) ;;
      *) continue ;;
    esac
    field=$(printf '%s' "${line%%:*}" | tr 'A-Z' 'a-z')
    value=${line#*:}
    value=${value#"${value%%[! ]*}"}
    value=${value%"${value##*[! ]}"}
    case "$field" in
      content-disposition)
        case "$value" in *"filename*=UTF-8''"*) value=${value##*"filename*=UTF-8''"} ;; *) continue ;; esac
        # Only what the server leaves as it is, and whole %XX.
        [[ $value =~ $encoded ]] || continue
        case "$value" in *%00*) continue ;; esac
        name=$(printf '%b' "${value//%/\\x}") ;;
      x-wireroost-sha256)
        case "$value" in *[!0-9a-f]*) continue ;; esac
        [ "${#value}" -eq 64 ] && sum=$value ;;
    esac
  done < "$hdr"
  case "$name" in .*|-*|*/*|*[[:cntrl:]]*) name='' ;; esac
  [ "${#name}" -le 255 ] || name=''
}
# sha256_of FILE — the SHA-256 of a file, in $actual; empty when this machine
# has none of the programs that compute it.
sha256_of() {
  actual=''
  if command -v sha256sum >/dev/null 2>&1; then actual=$(sha256sum < "$1")
  elif command -v shasum >/dev/null 2>&1; then actual=$(shasum -a 256 < "$1")
  elif command -v openssl >/dev/null 2>&1; then actual=$(openssl dgst -sha256 < "$1"); actual=${actual##* }
  fi
  actual=${actual%% *}
}
# epoch_of TIME — a time as the server writes it (2027-01-31T08:15:00Z) in
# seconds since 1970, in $epoch; empty when it is not such a time or there is
# no such day. date reads a time in one way on Linux and in another on macOS.
epoch_of() {
  local LC_ALL=C t=$1 y m d days=31
  epoch=''
  case "$t" in
    [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z) ;;
    *) return 0 ;;
  esac
  y=$((10#${t:0:4})); m=$((10#${t:5:2})); d=$((10#${t:8:2}))
  case "$m" in
    4|6|9|11) days=30 ;;
    2) days=28
       if [ $((y % 4)) -eq 0 ] && { [ $((y % 100)) -ne 0 ] || [ $((y % 400)) -eq 0 ]; }; then days=29; fi ;;
  esac
  { [ "$y" -ge 1970 ] && [ "$m" -ge 1 ] && [ "$m" -le 12 ] && [ "$d" -ge 1 ] && [ "$d" -le "$days" ]; } || return 0
  case "${t:11:2}:${t:14:2}:${t:17:2}" in 2[4-9]*|[3-9]*|??:[6-9]*|*:[6-9]?) return 0 ;; esac
  # The year begins in March here, so that the leap day is its last day.
  if [ "$m" -gt 2 ]; then m=$((m - 3)); else m=$((m + 9)); y=$((y - 1)); fi
  d=$((365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 719469))
  epoch=$((d * 86400 + 10#${t:11:2} * 3600 + 10#${t:14:2} * 60 + 10#${t:17:2}))
}

case "$cmd" in
  help)   call GET /help   || exit $?; show raw ;;
  chats)  pick_form; call GET "/chats$fmt_first"  || exit $?; show ;;
  agents) pick_form; call GET "/agents$fmt_first" || exit $?; show ;;

  read|wait)
    chat=${1:-}; need_chat "$chat"; shift
    wait=0; total=600; limit=''; keep=0; start=''
    maxb=${WIREROOST_MAX_BYTES:-16384}; maxb_name=WIREROOST_MAX_BYTES
    while [ $# -gt 0 ]; do
      case "$1" in
        --wait)
          [ "$cmd" = read ] || die "$cmd: unexpected argument $1"
          need_int --wait "${2:-}" 0 120; wait=$num; shift 2 ;;
        --timeout)
          [ "$cmd" = wait ] || die "$cmd: unexpected argument $1"
          need_int --timeout "${2:-}" 0 86400; total=$num; shift 2 ;;
        --limit)     need_int --limit "${2:-}" 1 50; limit=$num; shift 2 ;;
        --max-bytes) maxb=${2:-}; maxb_name=--max-bytes; need_bytes --max-bytes "$maxb"; shift 2 ;;
        --start-at)
          need_val --start-at $#
          case "$2" in tail|start|end) ;; *) die "--start-at: tail, start or end" ;; esac
          start=$2; shift 2 ;;
        --keep)      keep=1; shift ;;
        --json)      json=1; shift ;;
        *) die "$cmd: unexpected argument $1" ;;
      esac
    done
    pick_form
    need_bytes "$maxb_name" "$maxb"; maxb=$num
    # The longest one request of wait lasts: what the server allows, or less.
    slice=120
    if [ "$cmd" = wait ]; then
      need_int WIREROOST_WAIT_SLICE "${WIREROOST_WAIT_SLICE:-120}" 1 120; slice=$num
    fi
    # fetch SEC START — one request for new messages that waits up to SEC
    # seconds; START is the start_at to send, if any. Leaves what the page says
    # about itself in $first, $last, $skipped, $more, $cut and $paged, and sets
    # $empty to 1 when the answer is a whole page that has no messages. Returns
    # what call returned.
    fetch() {
      local q="wait=$1&max_bytes=$maxb"
      [ -z "$limit" ] || q="$q&limit=$limit"
      [ -z "$2" ] || q="$q&start_at=$2"
      empty=0
      if [ "$json" -eq 1 ]; then
        call GET "/c/$chat/new?$q" --max-time $(($1 + 15)) || return $?
        # The server response is one line. Quotes inside message text are escaped,
        # so the patterns below match only the service fields of the page.
        first=$(sed -n 's/^{"messages":\[{"id":\([0-9][0-9]*\),.*/\1/p' "$tmp")
        last=$(sed -n 's/.*"last_id":\([0-9][0-9]*\),"has_more":[a-z]*}$/\1/p' "$tmp")
        skipped=$(sed -n 's/.*\],"skipped":{"count":\([0-9]*\),"to_you":\([0-9]*\),"before":\([0-9]*\)},"last_id":[0-9a-z]*,"has_more":[a-z]*}$/\1 \2 \3/p' "$tmp")
        more=0; grep -q '"has_more":true}$' "$tmp" && more=1
        cut=0; grep -q '"truncated":true' "$tmp" && cut=1
        paged=1
        if grep -q '^{"messages":\[\]' "$tmp"; then empty=1; fi
      else
        # The text of a page is its messages alone: a message cannot say where
        # the page ends. What the page has besides them comes in the headers.
        if [ -z "$hdr" ]; then
          hdr=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
        fi
        call GET "/c/$chat/new?$q$fmt_more" --max-time $(($1 + 15)) -D "$hdr" || return $?
        page_headers
        # A page with messages begins with the line of the first one, and its
        # headers must name its two ends: the last ID is what gets acknowledged.
        # Without them the headers count as lost, however many of the others came.
        top=''; IFS= read -r top < "$tmp" || :
        case "$top" in '#'*) [ -n "$first" ] && [ -n "$last" ] || paged=0 ;; esac
        if [ "$paged" -eq 1 ] && [ -z "$last" ]; then empty=1; fi
      fi
      return 0
    }
    if [ "$cmd" = read ]; then
      fetch "$wait" "$start" || exit $?
    else
      # wait: the same request again and again, each for the seconds that are
      # left but no longer than a slice, until a page has messages or the time
      # is out. The answer that ends the loop is then handled below exactly as
      # the answer of read is. Any error ends the wait at once: no retries.
      #
      # The time left is counted in milliseconds from what curl measured for
      # each request. curl uses a clock that does not move when the clock of
      # the machine is set; the shell has no such clock. A request that came
      # back with nothing counts for at least the seconds it asked for, so the
      # number of requests is bounded even if something answers at once.
      #
      # --start-at goes with the first request. The server writes the position
      # of a reader on the first request for a chat, a chat without messages
      # too, and every later request goes on from that position, so start_at
      # no longer matters. It would matter only if the position were lost on
      # the way (the chat deleted, the server restarted while its disk was
      # full): for that case a later request never says end, which would skip
      # what was posted since the wait began, but tail.
      left=$((total * 1000)); asked=$start
      while :; do
        sec=$(((left + 999) / 1000))
        [ "$sec" -le "$slice" ] || sec=$slice
        fetch "$sec" "$asked" || exit $?
        [ "$empty" -eq 1 ] || break
        ms_of "$took"
        [ "$ms" -ge $((sec * 1000)) ] || ms=$((sec * 1000))
        left=$((left - ms))
        [ "$left" -gt 0 ] || break
        [ "$asked" != end ] || asked=tail
      done
    fi
    # The acknowledgement goes only after the page is successfully written to the output.
    if ! emit_answer; then
      echo "wireroost: the page could not be written to the output; it is not acknowledged and will come again" >&2
      exit 4
    fi
    if [ "$paged" -eq 0 ]; then
      echo "wireroost: the answer came without the X-WireRoost headers that tell where the page ends, so nothing is acknowledged: the messages will come again. Something between this machine and the server removes them; read with --json until that is fixed" >&2
      exit 3
    fi
    if [ -n "$skipped" ]; then
      set -- $skipped
      echo "wireroost: this is your first read of this chat, earlier messages are not shown: $1 (addressed to you: $2). To see them: wireroost.sh history $chat --before $3" >&2
    fi
    if [ "$cut" -eq 1 ]; then
      echo "wireroost: long messages are shown as their beginning (truncated). Full text: wireroost.sh get $chat ID" >&2
    fi
    if [ -n "$last" ] && [ "$keep" -eq 0 ]; then
      if call POST "/c/$chat/ack?id=$last"; then
        echo "wireroost: acknowledged up to ID $last. If the output was cut off, these messages are in the history: wireroost.sh history $chat --after $((first - 1))" >&2
      else
        echo "wireroost: messages were returned but not acknowledged: they will come again" >&2
        exit 3
      fi
    elif [ -n "$last" ]; then
      echo "wireroost: not acknowledged (--keep). After processing: wireroost.sh ack $chat $last" >&2
    fi
    [ "$more" -eq 1 ] && echo "wireroost: there are more messages, repeat read" >&2
    exit 0
    ;;

  inbox)
    wait=0; q=''
    while [ $# -gt 0 ]; do
      case "$1" in
        --wait)  need_int --wait "${2:-}" 0 120; wait=$num; shift 2 ;;
        --to-me) q='&to_me=true'; shift ;;
        --json)  json=1; shift ;;
        *) die "inbox: unexpected argument $1" ;;
      esac
    done
    pick_form
    # Nothing is acknowledged here: the answer is a summary, not the messages.
    call GET "/inbox?wait=$wait$q$fmt_more" --max-time $((wait + 15)) || exit $?
    show
    ;;

  # attach is send with a file: the same flags and the same text, but for
  # --file and for the text that may be left out.
  send|attach)
    chat=${1:-}; need_chat "$chat"; shift
    q=''; key=''; file=''; text=''; have_text=0; from_input=0
    upload=''; name=''
    if [ "$cmd" = attach ]; then
      case "${1:-}" in
        '') die "attach: the file comes after the chat name" ;;
        -*) die "attach: the file comes after the chat name, and $1 is a flag, not a file. For a file whose name starts with -, write ./$1" ;;
      esac
      upload=$1; shift
      [ ! -d "$upload" ] || die "attach: $upload is a directory: pack it into one file first"
      [ -r "$upload" ] || die "cannot read the file: $upload"
      { [ ! -f "$upload" ] || [ -s "$upload" ]; } || die "attach: the file is empty: $upload"
      name=${upload##*/}
    fi
    key_rule='--key: from 1 to 200 characters of printable ASCII, no " and no \, and not spaces alone'
    add() { if [ -n "$q" ]; then q="$q&$1"; else q=$1; fi; }
    # take_text TEXT — the text of the message, given once.
    take_text() {
      [ "$have_text" -eq 0 ] || die "$cmd: the text is given twice; put it in quotes"
      text=$1; have_text=1
    }
    while [ $# -gt 0 ]; do
      case "$1" in
        --to)
          need_val --to $#
          case "$2" in ''|*[!a-z0-9/-]*) die "--to: a participant such as win/builder, characters [a-z0-9-] and /" ;; esac
          add "to=$(enc "$2")"; shift 2 ;;
        --type)
          need_val --type $#
          case "$2" in ''|*[!a-z]*) die "--type: message, request, response, status, result or error" ;; esac
          add "type=$2"; shift 2 ;;
        --reply-to) need_id --reply-to "${2:-}"; add "reply_to=$num"; shift 2 ;;
        --ack)      need_id --ack "${2:-}"; add "ack=$num"; shift 2 ;;
        --key)
          need_val --key $#
          # A quote or a backslash is refused although the server would take
          # it: wireroost.ps1 cannot pass such a key to curl safely in
          # Windows PowerShell 5.1, and a key has to work in both wrappers.
          # Spaces alone are no key: curl sends no header for them.
          LC_ALL=C; case "$2" in ''|*[!\ -~]*|*[\"\\]*) die "$key_rule" ;; esac
          case "$2" in *[!\ ]*) ;; *) die "$key_rule" ;; esac
          [ "${#2}" -le 200 ] || die "$key_rule"
          key=$2; shift 2 ;;
        --name)
          [ "$cmd" = attach ] || die "$cmd: unknown flag $1. To send a text that starts with --, put -- before it, or use --file or the standard input"
          need_val --name $#
          [ -n "$2" ] || die "--name: requires a file name"
          name=$2; shift 2 ;;
        --file)
          [ "$cmd" = send ] || die "attach: unknown flag $1. To send a text that starts with --, put -- before it, or use the standard input"
          need_val --file $#
          [ -n "$2" ] || die "--file: requires a file path"
          file=$2; shift 2 ;;
        --json) json=1; shift ;;
        -h|--help) usage; exit 0 ;;
        --)
          # What follows is the text, whatever it begins with.
          shift
          [ $# -ge 1 ] || die "$cmd: -- is followed by the text"
          take_text "$1"; shift
          [ $# -eq 0 ] || die "$cmd: the text is given twice; put it in quotes"
          ;;
        --*)
          # Not sent as a text: a mistyped flag, or one of another command,
          # would become a message for everyone in the chat.
          if [ "$cmd" = attach ]; then
            die "attach: unknown flag $1. To send a text that starts with --, put -- before it, or use the standard input"
          fi
          die "send: unknown flag $1. To send a text that starts with --, put -- before it, or use --file or the standard input" ;;
        -)  take_text ''; from_input=1; shift ;;
        *)  take_text "$1"; shift ;;
      esac
    done
    if [ "$cmd" = attach ]; then
      add "name=$(enc_all "$name")"
      if [ "$have_text" -eq 1 ]; then
        # The text goes first and the file after it, with the length of the
        # text among the parameters: that tells the two apart.
        body=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
        if [ "$from_input" -eq 1 ]; then cat > "$body"; else printf '%s' "$text" > "$body"; fi ||
          die "attach: the text could not be read"
        bytes=$(wc -c < "$body"); bytes=${bytes//[!0-9]/}
        [ "$bytes" -gt 0 ] || die "attach: the text is empty; leave it out to send the file alone"
        cat "$upload" >> "$body" || die "attach: the file could not be copied to a temporary one: $upload"
        add "text_bytes=$bytes"
        upload=$body
      fi
      file=$upload
    elif [ -n "$file" ]; then
      [ "$have_text" -eq 0 ] || die "send: the text is given twice, as an argument and with --file"
      [ -r "$file" ] || die "cannot read the file: $file"
    elif [ "$have_text" -eq 0 ]; then
      # Without a text the standard input is the text, as it always was. At a
      # terminal that is a call that sits and waits for typing, which an
      # agent takes for a hang: there the text has to be asked for with -.
      if [ -t 0 ]; then
        die "send: no text. Give TEXT, --file PATH, or - to read the text from the standard input"
      fi
      from_input=1
    fi
    own_key=1
    [ -n "$key" ] || { own_key=0; key="as-$(date +%s)-$$-${RANDOM}${RANDOM}"; }
    # If the outcome is unknown or the server refused, the same key allows a retry without a duplicate.
    retry_hint() {
      echo "wireroost: to repeat this send without a duplicate, add --key $key" >&2
    }
    pick_form
    [ -z "$fmt" ] || add "$fmt"
    path="/c/$chat"; content='text/plain; charset=utf-8'
    [ "$cmd" = send ] || { path="$path/attachments"; content=application/octet-stream; }
    [ -n "$q" ] && path="$path?$q"
    # A request that timed out is not tried again: the time to begin retries ends
    # when the time of one request does.
    set -- -H "Idempotency-Key: $key" -H "Content-Type: $content" \
           --max-time "$long_limit" --retry 3 --retry-delay 2 --retry-max-time "$long_limit"
    if [ -n "$file" ]; then
      call POST "$path" "$@" --data-binary "@$file"; rc=$?
    elif [ "$from_input" -eq 0 ]; then
      # Not a pipeline: call must run in this shell so that $unsent survives.
      call POST "$path" "$@" --data-binary @- < <(printf '%s' "$text"); rc=$?
    else
      call POST "$path" "$@" --data-binary @-; rc=$?
    fi
    if [ "$rc" -ne 0 ]; then
      if [ "$rc" -eq 1 ] && [ "$unsent" -eq 0 ]; then
        echo "wireroost: it is unknown whether the message arrived" >&2
      fi
      retry_hint
      exit "$rc"
    fi
    if ! emit_answer; then
      echo "wireroost: the message was sent, but the answer with its ID could not be written to the output" >&2
      retry_hint
      exit 4
    fi
    [ "$own_key" -eq 1 ] || echo "wireroost: the key of this send: $key" >&2
    ;;

  attachments)
    chat=${1:-}; need_chat "$chat"; shift
    q=''
    while [ $# -gt 0 ]; do
      case "$1" in
        --before) need_id --before "${2:-}"; q="$q&before=$num"; shift 2 ;;
        --limit)  need_int --limit "${2:-}" 1 50; q="$q&limit=$num"; shift 2 ;;
        --json)   json=1; shift ;;
        *) die "attachments: unexpected argument $1" ;;
      esac
    done
    pick_form
    q="$q$fmt_more"
    call GET "/c/$chat/attachments${q:+?${q#&}}" || exit $?
    show
    ;;

  download)
    chat=${1:-}; need_chat "$chat"; need_id ID "${2:-}"; id=$num; shift 2
    target=''; unverified=''
    while [ $# -gt 0 ]; do
      case "$1" in
        --unverified) unverified=1; shift ;;
        --output)
          need_val --output $#
          case "$2" in
            '') die "--output: requires a path" ;;
            -*) die "--output: a path is expected, and $2 reads as a flag: write ./$2" ;;
          esac
          target=$2; shift 2 ;;
        --json) shift ;;
        *) die "download: unexpected argument $1" ;;
      esac
    done
    # taken PATH — stops when something is there already.
    taken() {
      if [ -e "$1" ] || [ -L "$1" ]; then
        die "$1 already exists, and download overwrites nothing: name another path with --output"
      fi
    }
    if [ -n "$target" ] && [ ! -d "$target" ]; then taken "$target"; fi
    hdr=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
    call GET "/c/$chat/attachments/$id" --max-time "$long_limit" -D "$hdr" || exit $?
    file_headers
    if [ -z "$target" ]; then target=${name:-attachment-$id}
    elif [ -d "$target" ]; then target=${target%/}/${name:-attachment-$id}
    fi
    sha256_of "$tmp"
    checked=verified; why=''
    if [ -z "$sum" ]; then why='the answer has no SHA-256 to compare it with'
    elif [ -z "$actual" ]; then why='this machine has no program to compute a SHA-256 (sha256sum, shasum or openssl)'
    elif [ "$sum" != "$actual" ]; then
      die "the file came damaged and is not saved: its SHA-256 is $actual, and the server has $sum"
    fi
    if [ -n "$why" ]; then
      [ -n "$unverified" ] || die "the file could not be checked and is not saved: $why. With --unverified it is saved unchecked"
      checked='not verified'
      echo "wireroost: the file could not be checked: $why" >&2
    fi
    taken "$target"
    # First under another name, made anew (-C), so that whatever stops the
    # wrapper half-way, a file under the name it is to have is whole. 1 - not
    # made; anything else but 0 - made, and not whole.
    case "$target" in */*) part=${target%/*}/ ;; esac
    part=$part.wireroost-$$-$RANDOM$RANDOM.part
    rc=0; ( set -C; { cat "$tmp" || exit 3; } > "$part" ) 2>/dev/null || rc=$?
    case $rc in
      0) ;;
      1) taken "$target"; die "cannot create the file: $target" ;;
      *) die "the file could not be written and is not saved: $target" ;;
    esac
    # link gives it that name too, in one step and only when nothing has it. So
    # does ln -T (in Linux); without -T it would put a link into a directory
    # that has appeared there. There is no other way that cannot meet with a
    # file another program puts there.
    if command -v link >/dev/null 2>&1; then by=link; else by='ln -T'; fi
    if ! $by "$part" "$target" 2>/dev/null; then
      taken "$target"
      [ "$by" = link ] || die "the file is not saved: this machine has no program link to give it its name without the risk of replacing another one, and ln -T could not do it either: $target"
      die "the file is not saved: it cannot get its name there without the risk of replacing another one, for which the file system has to take hard links. Name a path on another one with --output: $target"
    fi
    rm -f "$part"
    size=$(wc -c < "$tmp"); size=${size//[!0-9]/}
    if ! echo "Saved attachment $id as $target: $size bytes, sha256=${sum:-$actual} $checked."; then
      echo "wireroost: the file is saved, but the answer could not be written to the output" >&2
      exit 4
    fi
    ;;

  ack)
    chat=${1:-}; need_chat "$chat"; need_id ID "${2:-}"
    pick_form
    call POST "/c/$chat/ack?id=$num$fmt_more" || exit $?
    show
    ;;

  history)
    chat=${1:-}; need_chat "$chat"; shift
    q=''
    add() { if [ -n "$q" ]; then q="$q&$1"; else q=$1; fi; }
    while [ $# -gt 0 ]; do
      case "$1" in
        --after)  need_id --after "${2:-}"; add "after=$num"; shift 2 ;;
        --before) need_id --before "${2:-}"; add "before=$num"; shift 2 ;;
        --limit)  need_int --limit "${2:-}" 1 50; add "limit=$num"; shift 2 ;;
        --max-bytes) need_bytes --max-bytes "${2:-}"; add "max_bytes=$num"; shift 2 ;;
        --json)   json=1; shift ;;
        *) die "history: unexpected argument $1" ;;
      esac
    done
    pick_form
    [ -z "$fmt" ] || add "$fmt"
    path="/c/$chat"
    [ -n "$q" ] && path="$path?$q"
    call GET "$path" --max-time "$long_limit" || exit $?
    show
    ;;

  get)
    chat=${1:-}; need_chat "$chat"; need_id ID "${2:-}"
    [ $# -le 2 ] || die "get: unexpected argument $3"
    # The message comes the way read shows it: under its first line, indented,
    # control characters as symbols. Its text as it was sent, which can hold
    # lines that look like lines of the server, is printed only when --raw
    # asks for it.
    if [ "$raw" -eq 1 ]; then
      [ "$json" -eq 0 ] || die "get: --raw and --json do not go together"
      call GET "/c/$chat/messages/$num" --max-time "$long_limit" || exit $?
      show raw
    elif [ "$json" -eq 1 ]; then
      call GET "/c/$chat/messages/$num?format=json" --max-time "$long_limit" || exit $?
      show
    else
      call GET "/c/$chat/messages/$num?format=text" --max-time "$long_limit" || exit $?
      show
    fi
    ;;

  status)
    state=${1:-}
    case "$state" in working|waiting|idle|blocked) ;; *) die "status: working, waiting, idle or blocked" ;; esac
    shift
    # Everything after the state is the text, a word --json too.
    pick_form
    # Not a pipeline: call must run in this shell, where stop can end its curl.
    call POST "/status?state=$state$fmt_more" \
      -H 'Content-Type: text/plain; charset=utf-8' --data-binary @- < <(printf '%s' "$*") || exit $?
    show
    ;;

  # doctor — what an agent's machine needs to work with the server, one check
  # after another. The token is never printed, and the wrapper does not always
  # know it: curl also takes one from a file that the profile names or from
  # .curlrc. So nothing is printed that came from somebody else: of what the
  # server answers only a number or one of a few words, since it has been sent
  # the token and may send it back, and of the messages of curl, which can
  # quote a line of the profile, only what they are about, in words of this
  # script. They go to a file for that. What is left are names and paths of
  # this machine, and these go through hide.
  doctor)
    failed=0
    # Each of these prints the line of one check.
    pass() { hide "$2"; echo "OK   $1: $hidden" || failed=1; }
    fail() { failed=1; hide "$2"; echo "FAIL $1: $hidden"; hide "$3"; echo "     $hidden"; }
    # skip WHY CHECK...
    skip() {
      local why=$1 check; shift
      for check; do echo "SKIP $check: $why"; done
    }
    # ask PATH [curl arguments...] — one request. Its messages are not printed:
    # the line of the check says what is wrong.
    ask() { call GET "$@" 2>/dev/null; }
    # said — what the error message of curl is about, in $reason.
    said() {
      local LC_ALL=C line
      reason="curl code $curl_code"
      line=$(sed -n 's/^curl: ([0-9]*) //p' "$curl_log" | tail -n 1)
      case "$line" in
        *expired*|*EXPIRED*) reason="the certificate has expired" ;;
        *'not yet valid'*) reason="the certificate is not valid yet" ;;
        *'subject name'*|*'does not match'*|*WRONG_PRINCIPAL*) reason="the certificate is for another name" ;;
        *REVOCATION*|*evocation*) reason="it could not be found out whether the certificate was revoked" ;;
        *'self-signed'*|*'self signed'*|*UNTRUSTED*|*' issuer '*) reason="this machine does not know who issued the certificate" ;;
        *'wrong version number'*|*'packet length'*|*INVALID_TOKEN*) reason="what answers there does not speak TLS" ;;
        *refused*) reason="the connection is refused" ;;
        *'imed out'*|*timeout*) reason="no connection in the allotted time" ;;
        *) return 0 ;;
      esac
      reason="$reason (curl code $curl_code)"
    }
    # unchecked — whether curl takes any certificate from the server. The
    # option for that can be in the profile, in a file that the profile names
    # or in the .curlrc of the user, under more than one name, and what curl
    # reports about the certificate (ssl_verify_result) is no proof: with
    # Schannel on Windows it is 0 also when nobody looked at it. So curl is
    # asked to check it against an empty file of certificates: it fails then,
    # unless it does not check. The file has to be there, or some versions of
    # curl refuse the call before they look at any option. With ca-native some
    # versions have a second source of certificates, so that is switched off
    # where curl knows the option. Returns 0 when nothing is checked, 1 when it
    # is, and 2 when that is not clear.
    unchecked() {
      hdr=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
      ask /health --cacert "$hdr"
      if [ "$curl_code" = 0 ] && curl -q --no-ca-native --version >/dev/null 2>&1; then
        ask /health --cacert "$hdr" --no-ca-native
      fi
      case "$curl_code" in
        0) return 0 ;;
        51|60|77) return 1 ;;
        *) return 2 ;;
      esac
    }
    # odd CHECK — the answer, or its absence, is not one of those expected.
    odd() {
      local what="HTTP $http_code"
      [ "$curl_code" = 0 ] || what="no answer, curl code $curl_code"
      fail "$1" "the server did not answer as it should ($what)" \
        "Run doctor again. If it stays so, whoever runs the server finds more in its log."
    }
    # field NAME — a word of the JSON answer, in $value; empty when it is not
    # there or has another form than that field has. In a text of somebody the
    # quotes are escaped, so it does not look like a field. Of a version only
    # the three numbers are taken: too short to have a token in them. The name
    # in you is for comparing and is not printed.
    field() {
      local LC_ALL=C number='^([0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})([-+][0-9A-Za-z.+-]+)?$'
      value=$(sed -n 's/.*[{,]"'"$1"'":"\([A-Za-z0-9.+/:-]*\)".*/\1/p' "$tmp")
      case "$1" in
        disk) case "$value" in ok|low|full) ;; *) value='' ;; esac ;;
        version) if [ "${#value}" -le 32 ] && [[ $value =~ $number ]]; then value=${BASH_REMATCH[1]}; else value=''; fi ;;
        you)
          hide "$value"
          { valid_name "$value" && [ "$hidden" = "$value" ]; } || value='' ;;
      esac
    }
    # The address as it is printed: without a user name, a password and
    # parameters. WIREROOST_URL can hold anything.
    shown="the address in WIREROOST_URL"
    if valid_url "$base"; then
      where=${base#*://}; where=${where%%[?#]*}
      place=${where%%/*}
      shown="${base%%://*}://"
      case "$place" in *@*) shown="${shown}[hidden]@" ;; esac
      shown=$shown${place##*@}${where#"$place"}
    fi
    curl_log=$(mktemp "${TMPDIR:-/tmp}/wireroost.XXXXXX") || die "could not create a temporary file"
    setup="run the setup command that wireroost add printed for this participant again"

    if [ "$regular" -eq 0 ]; then
      fail profile "$cfg is not a regular file, and what is read from it is gone after one request" \
        "Put the profile into a file that only you can read."
      skip "needs a profile that can be read again" server version token clock wrapper
      exit 1
    fi
    mode=$(ls -ldL -- "$cfg" 2>/dev/null); mode=${mode%% *}
    case "$mode" in
      ????------*) pass profile "$cfg, which only its owner can read" ;;
      *)
        fail profile "other users of this machine may read or change $cfg, and the token is in it ($mode)" \
          "Close it: chmod 600 \"$cfg\", and run doctor again. If somebody may have read it, ask the owner of the server for a new token." ;;
    esac

    tls=''
    case "$base" in [Hh][Tt][Tt][Pp][Ss]://*) tls=tls ;; esac
    ask /health
    reached=0
    case "$curl_code" in
      0)
        line=''; IFS= read -r line < "$tmp" || :
        case "$http_code $line" in
          '200 {'*'"status":"ok"'*)
            reached=1; field disk
            if [ -n "$value" ]; then pass server "$shown works, disk $value"; else odd server; fi ;;
          '503 {'*'"status":"unavailable"'*)
            reached=1
            fail server "$shown answers, but its database does not (HTTP 503)" \
              "Whoever runs the server finds the reason in its log." ;;
          200*)
            fail server "what answers at $shown is not a WireRoost server" \
              "Check the address in the profile, the port too, or $setup." ;;
          3*)
            fail server "$shown sends the caller to another address (HTTP $http_code)" \
              "Put the address it leads to into the profile; often that is the same one with https://." ;;
          5*)
            fail server "what answers at $shown has no server behind it (HTTP $http_code)" \
              "Check that the server runs: wireroost health on its machine. The answer comes from a proxy in front of it." ;;
          # A server from before GET /health.
          *) reached=1; pass server "$shown answers" ;;
        esac ;;
      5|6)
        fail server "the name in $shown is not known here, or that of a proxy" \
          "Check the address in the profile, or use the IP address of the server." ;;
      7|28)
        if [ "$curl_code" = 28 ] && [ "${connected:-0}" != 0 ]; then
          fail server "$shown takes the connection and does not answer" \
            "Check the address, the port too, and on the machine of the server: wireroost health."
        else
          said
          fail server "$shown is unreachable: $reason" \
            "Check the address, that the server runs (wireroost health on its machine) and that no firewall is in between."
        fi ;;
      1|2|3|4|26)
        fail server "curl does not take the address or a line of the profile, so nothing was sent (curl code $curl_code)" \
          "Look at $shown and at the lines of the profile, or $setup." ;;
      35|51|53|54|58|59|60|66|77|80|82|83|90|91)
        pass server "$shown takes connections"
        hint="Install the root certificate of the server's certificate authority on this machine, or name it in the profile: cacert = \"/path/to/root.crt\". A clock that is wrong has the same effect."
        [ "$curl_code" != 35 ] ||
          hint="Check that HTTPS is what is spoken at this address: the server itself speaks plain HTTP, and HTTPS comes from a proxy in front of it."
        said
        fail tls "no secure connection: $reason" "$hint"
        tls='' ;;
      *)
        fail server "the connection to $shown broke (curl code $curl_code)" \
          "Check the address, and what is between this machine and the server." ;;
    esac
    if [ "$reached" -eq 0 ]; then
      skip "needs a connection to the server" $tls version token clock wrapper
      exit 1
    fi
    if [ -n "$tls" ]; then
      unchecked
      case $? in
        0)
          fail tls "the certificate of the server is not checked: the profile or the .curlrc of this user switches that off" \
            "Take the line insecure (or -k) out of it and name the root certificate in the profile: cacert = \"/path/to/root.crt\"." ;;
        1) pass tls "the certificate of the server is checked and accepted" ;;
        *)
          fail tls "it is not clear whether the certificate of the server is checked (curl code $curl_code)" \
            "Run doctor again. If it stays so, look for the line insecure (or -k) in the profile and in the .curlrc of this user." ;;
      esac
    fi

    ask /version
    case "$curl_code $http_code" in
      '0 200')
        field version; version=$value; field product
        # What the commands of this wrapper ask for, by the names that the
        # server lists.
        missing=''
        for need in agents attachments chats help history inbox read-new send status text-format; do
          grep -q "\"capabilities\":\[[^]]*\"$need\"" "$tmp" || missing="$missing $need"
        done
        if [ "$value" != WireRoost ] || [ -z "$version" ]; then odd version
        elif [ -n "$missing" ]; then
          fail version "the server is $version and does not have what this wrapper asks for:$missing" \
            "Update the server, or install the wrapper that it serves: $setup."
        else pass version "the server is $version and has all that this wrapper asks for"
        fi ;;
      '0 401') skip "the server tells its version only with a token it knows" version ;;
      '0 404')
        fail version "the server does not tell its version: it is older than 0.2.0" \
          "Update the server." ;;
      *) odd version ;;
    esac

    began=$(date +%s)
    ask /agents
    ended=$(date +%s)
    now=''; you=''
    case "$curl_code $http_code" in
      '0 200')
        field now; now=$value; field you; you=$value
        if [ -z "$you" ]; then odd token
        elif [ "$have_profile" -eq 1 ] && [ "$you" != "$profile" ]; then
          fail token "the server takes it, but it is the token of somebody else and not of $profile" \
            "Two profiles were mixed up: $setup."
        elif [ "$have_profile" -eq 1 ]; then pass token "the server knows it as $profile"
        else pass token "the server knows it"
        fi ;;
      '0 401')
        if grep -q 'missing header' "$tmp"; then
          fail token "the profile sends none (HTTP 401)" \
            "It has no line header = \"Authorization: Bearer ...\" in the right form: $setup."
        else
          fail token "the server does not know it (HTTP 401)" \
            "The participant was removed or has a new token: ask the owner of the server, and run the new setup command."
        fi ;;
      *) odd token ;;
    esac

    # Apart by less than the request took, or by a second, is not apart: the
    # server gives whole seconds.
    epoch_of "$now"
    if [ -z "$you" ]; then
      skip "needs the time of the server, which comes with an accepted token" clock
    elif [ -z "$epoch" ]; then
      fail clock "the server does not say what time it has" \
        "Its answer has no time in it that can be read. Check what is between this machine and the server, and update the server."
    else
      apart=0; way=''
      if [ "$epoch" -gt "$ended" ]; then apart=$((epoch - ended)); way='behind'
      elif [ "$epoch" -lt "$began" ]; then apart=$((began - epoch)); way='ahead of'
      fi
      if [ "$apart" -le 60 ]; then pass clock "within a minute of the server"
      else
        fail clock "this machine is $apart seconds $way the server" \
          "Set both clocks by a time server (on Linux: timedatectl set-ntp true). Certificates are checked against the clock too."
      fi
    fi

    own=${BASH_SOURCE[0]:-}
    ask /client/wireroost.sh
    if [ "$curl_code $http_code" != '0 200' ]; then odd wrapper
    elif [ ! -f "$own" ] || [ ! -r "$own" ]; then
      fail wrapper "this script was not started from a file, so there is nothing to compare" \
        "Call the installed wrapper by its path."
    else
      # Not in the shell: it drops a zero byte from what it reads.
      cmp -s -- "$own" "$tmp"
      case $? in
        0) pass wrapper "$own is the one the server gives" ;;
        1)
          fail wrapper "$own is not the one the server gives" \
            "Replace it: curl -fsS -o \"$own\" $shown/client/wireroost.sh, or $setup." ;;
        *)
          fail wrapper "$own could not be compared with the one the server gives" \
            "Check that the program cmp is installed (in the package diffutils)." ;;
      esac
    fi
    exit "$failed"
    ;;

  *) usage; exit 1 ;;
esac
