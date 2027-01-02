# wireroost.ps1 — a curl wrapper for agents that use WireRoost (Windows PowerShell 5.1 and PowerShell 7).
# SPDX-License-Identifier: Apache-2.0
# Copyright 2026 Vadim Smirnov
#
# The main thing: `read` gets new messages and acknowledges the page once it is
# fully written to the output, so the agent need not remember a separate ACK.
#
# The answers are printed as short plain text, which the server makes
# (format=text); with --json the JSON answer of the server is printed as it is.
#
# Which agent is calling is set by its profile: one file with the server address
# and the token of one participant, written by the setup command of
# `wireroost add`. The profile is a curl configuration file and goes to curl as
# it is; the address is a comment line in it:
#   # wireroost-url: http://roost.local:8080
#   header = "Authorization: Bearer <token>"
#
#   --profile NAME         before the command: the profile of participant NAME,
#                          %LOCALAPPDATA%\wireroost\NAME.curl with / written as _
#   --json                 before or after the command: print the JSON answer
#                          instead of the text
#   WIREROOST_PROFILE      the same through the environment; --profile wins
#   WIREROOST_CURL_CONFIG  without a profile name: the path of the profile file
#   WIREROOST_URL          server address; wins over the address in the profile
#   WIREROOST_MAX_BYTES    default read page size (16384..65536)
#   WIREROOST_WAIT_SLICE   seconds one request of wait lasts at most (1..120)
#   WIREROOST_TIMEOUT      seconds a request that does not wait may last (1..3600)
#
# Run: powershell -ExecutionPolicy Bypass -File wireroost.ps1 --profile win/builder read release-1-2 --wait 60
#
# The file is saved as UTF-8 with a BOM: without it Windows PowerShell 5.1 misreads non-ASCII characters.

$ErrorActionPreference = 'Stop'
# A curl that fails is looked at below, by its exit code. A session of
# PowerShell 7.4 or newer can be set to throw in that case instead.
$PSNativeCommandUseErrorActionPreference = $false
$utf8 = New-Object System.Text.UTF8Encoding($false)
try { [Console]::OutputEncoding = $utf8; [Console]::InputEncoding = $utf8 } catch { }

function Show-Usage {
@'
Usage: wireroost.ps1 [--profile NAME] [--json] COMMAND [arguments]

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
                   wireroost.ps1 --profile win/builder read CHAT --wait 60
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
'@
}

# Every end of the script goes through here, so that the end of the file can
# tell a script that has ended from one that was stopped with Ctrl-C.
$script:ended = $false
function Exit-With([int]$code) {
    $script:ended = $true
    exit $code
}

# What is going on when a call cannot go on: empty, or profile while doctor
# looks for the profile and the address. What is wrong there is an answer of
# doctor and not an error; without them there is nothing more to check.
$script:step = ''
# The text without what doctor must not print: the tokens in $script:secrets,
# and whatever has the form of a token of this server.
$script:secrets = @()
function Hide-Secrets([string]$text) {
    foreach ($one in $script:secrets) { $text = $text.Replace($one, '[hidden]') }
    return $text -creplace '[0-9A-Fa-f]{64,}', '[hidden]'
}
function Fail([string]$message) {
    if ($script:step -ceq 'profile') {
        $lines = @("FAIL profile: $(Hide-Secrets $message)")
        foreach ($check in @('server', 'version', 'token', 'clock', 'wrapper')) { $lines += "SKIP ${check}: needs a profile" }
        [Console]::Out.Write(($lines -join "`n") + "`n")
        Exit-With 1
    }
    [Console]::Error.WriteLine("wireroost: $message")
    Exit-With 1
}

# Everything below is in this block, up to the end of the file, where Ctrl-C is
# looked after. It is not indented for it.
$tmpOut = $null; $tmpIn = $null; $tmpHdr = $null
try {

# The arguments of this call. Every documented call is "powershell -File
# wireroost.ps1 ...", and with -File PowerShell takes an argument that starts
# with a dash and has a colon in it for a parameter with its value and cuts it
# in two at the colon: the text "- Build 3.8.4: ready" would arrive as two
# arguments and "- step 2: tests" without its colon. The command line of the
# process has every argument as it was given, so when this script is the file
# the process was started with, the arguments are taken from there: what
# follows the name of this script.
#
# In any other call $args is what was given, and it is used as it is: a call
# from a PowerShell session or from another script, with -Command, or
# dot-sourced. Such a call has the line it was made with ($MyInvocation.Line);
# the call made by -File has none.
#
# A program that runs PowerShell inside itself and calls this script through
# its API has no such line either, and hands over $args whole, while the
# command line is that of the program: taken from there, the text of another
# call would be sent. So the command line is used only when this is the
# console of PowerShell (the API runs a script under another host) and this
# script is the first script file named on the command line, the one that
# PowerShell was started with: a script that calls this one through the API
# comes before it there. And it is not trusted further than that: what was
# taken from it has to agree with $args in everything that -File leaves
# alone, the arguments that do not start with a dash.
$all = @($args | ForEach-Object { [string]$_ })
# Whether the process was started for this call alone (-File), so that it may be
# ended with it: see the end of the file. In doubt it was not. A program that
# runs this script inside itself does so in another runspace than the first,
# whatever its command line is.
$script:ownProcess = $false
if (-not $MyInvocation.Line -and $PSCommandPath -and $Host.Name -ceq 'ConsoleHost') {
    try {
        $given = @([Environment]::GetCommandLineArgs())
        $own = $PSCommandPath -replace '\A.*[\\/]', ''
        $at = 0
        for ($i = 1; $i -lt $given.Count -and $at -eq 0; $i++) {
            $isOwn = [string]::Equals(($given[$i] -replace '\A.*[\\/]', ''), $own, [StringComparison]::OrdinalIgnoreCase)
            if (-not $isOwn -and $given[$i] -notmatch '\.ps1\z') { continue }
            if ($isOwn) { $at = $i }
            break
        }
        if ($at -gt 0) {
            $options = @($given[0..($at - 1)] | Select-Object -Skip 1)
            $script:ownProcess = [runspace]::DefaultRunspace.Id -eq 1 -and @($options -match '\A[-/](noe[a-z]*|c|com[a-z]*|cwa)\z').Count -eq 0
            $tail = @()
            if ($at + 1 -lt $given.Count) { $tail = @($given[($at + 1)..($given.Count - 1)]) }
            # The arguments with a dash are not compared: PowerShell cuts one
            # in two, takes the colon out of it, or drops it when it is the
            # last one and ends with a colon.
            $agrees = $true
            $j = 0
            foreach ($one in $tail) {
                if (-not $agrees) { break }
                # A dash of any kind: PowerShell takes the long ones for a dash too.
                if ($one -cmatch '\A[-\u2013\u2014\u2015]') { continue }
                while ($j -lt $all.Count -and $all[$j] -cne $one) { $j += 1 }
                $agrees = $j -lt $all.Count
                $j += 1
            }
            if ($agrees) { $all = @($tail | ForEach-Object { [string]$_ }) }
        }
    } catch { }
} elseif ($MyInvocation.Line -and $all -cnotcontains '--') {
    # In such a call PowerShell takes a bare -- for itself and drops it, and
    # what follows would be read as flags: "send CHAT -- '--json'" would send
    # the standard input. The text of the call still has it. The statement is
    # taken from the call stack, since the line alone can be a part of it, and
    # read by the parser of PowerShell; the call itself is the command in it
    # that begins where this script was called. A call that passes on what a
    # function was given (@args) does not show it, so then the call of that
    # function is looked at the same way.
    $dropped = $false
    try {
        $stack = @(Get-PSCallStack)
        $from = $MyInvocation
        for ($level = 1; $level -lt $stack.Count; $level++) {
            $passedOn = $false
            $statement = $stack[$level].Position
            $parsed = $null
            $parseErrors = $null
            $tree = [System.Management.Automation.Language.Parser]::ParseInput([string]$statement.Text, [ref]$parsed, [ref]$parseErrors)
            $isCall = { param($node) $node -is [System.Management.Automation.Language.CommandAst] }
            foreach ($call in $tree.FindAll($isCall, $true)) {
                $line = $call.Extent.StartLineNumber + $statement.StartLineNumber - 1
                $column = $call.Extent.StartColumnNumber
                if ($call.Extent.StartLineNumber -eq 1) { $column += $statement.StartColumnNumber - 1 }
                if ($line -ne $from.ScriptLineNumber -or $column -ne $from.OffsetInLine) { continue }
                foreach ($part in $call.CommandElements) {
                    if ($part -is [System.Management.Automation.Language.CommandParameterAst] -and $part.Extent.Text -ceq '--') { $dropped = $true }
                    if ($part -is [System.Management.Automation.Language.VariableExpressionAst] -and $part.Splatted) { $passedOn = $true }
                }
            }
            if ($dropped -or -not $passedOn) { break }
            $from = $stack[$level].InvocationInfo
        }
    } catch { }
    if ($dropped) {
        Fail "PowerShell dropped the -- of this call before the wrapper got it. Put it in quotes: send CHAT '--' TEXT"
    }
}
# The profile name: --profile before the command, else WIREROOST_PROFILE.
# ($profile itself is a variable of PowerShell, so the name is kept in $profileName.)
# --json asks for the JSON answer. It is a flag of the wrapper before the
# command and a flag of the command after it: each command takes it where it
# takes its own flags. It is never looked for in the value of another flag or
# in the text of status.
$script:json = $false
# What asks the server for plain text, as a parameter of a query; nothing
# with --json, and the answer is then JSON. A command asks for this once its
# arguments are read.
function Get-Form {
    if ($script:json) { return @() }
    return @('format=text')
}
$profileName = [string]$env:WIREROOST_PROFILE
$profileFrom = 'WIREROOST_PROFILE'
$haveProfile = $profileName -ne ''
$first = 0
while ($first -lt $all.Count) {
    if ($all[$first] -ceq '--json') {
        $script:json = $true
        $first += 1
    } elseif ($all[$first] -ceq '--profile') {
        if ($first + 1 -ge $all.Count) { Fail '--profile: requires a value' }
        $profileName = $all[$first + 1]; $profileFrom = '--profile'; $haveProfile = $true
        $first += 2
    } elseif ($all[$first].StartsWith('--profile=', [StringComparison]::Ordinal)) {
        $profileName = $all[$first].Substring(10); $profileFrom = '--profile'; $haveProfile = $true
        $first += 1
    } else {
        break
    }
}

if ($first -ge $all.Count) { Show-Usage; Exit-With 1 }
$cmd = $all[$first]
$rest = @()
if ($all.Count -gt $first + 1) { $rest = @($all[($first + 1)..($all.Count - 1)]) }
# Commands are matched by case, as wireroost.sh matches them.
if ($cmd -cin @('-h', '--help', 'usage')) { Show-Usage; Exit-With 0 }
# --json right after the command, for every command.
while ($rest.Count -gt 0 -and $rest[0] -ceq '--json') {
    $script:json = $true
    $rest = @($rest | Select-Object -Skip 1)
}
# -h or --help in the first place after a command prints the usage text, as it
# does in the place of the command. Without this "wait --help" would wait for
# messages in a chat named --help.
if ($rest.Count -gt 0 -and $rest[0] -cin @('-h', '--help')) { Show-Usage; Exit-With 0 }
# The same right after the chat name: "send CHAT --help" is a call for this
# text and must not send the message --help.
if ($cmd -cin @('read', 'wait', 'send', 'attach', 'attachments', 'download', 'ack', 'history', 'get') -and $rest.Count -gt 1 -and $rest[1] -cin @('-h', '--help')) {
    Show-Usage; Exit-With 0
}
# These commands have neither flags with values nor free text: --json is the
# flag in any place among their arguments, and so is --raw of get.
$raw = $false
if ($cmd -cin @('help', 'chats', 'agents', 'ack', 'get', 'doctor') -and $rest -ccontains '--json') {
    $script:json = $true
    $rest = @($rest | Where-Object { $_ -cne '--json' })
}
if ($cmd -ceq 'get' -and $rest -ccontains '--raw') {
    $raw = $true
    $rest = @($rest | Where-Object { $_ -cne '--raw' })
}
if ($cmd -ceq 'doctor') {
    # The argument is not repeated: it may be a token.
    if ($rest.Count -gt 0) { Fail 'doctor: takes no argument but --json' }
    $script:step = 'profile'
}

# A name or a path that leads to no profile is not repeated in the error: a
# token that was given in its place would end up in a log.
if ($haveProfile) {
    # A participant name: one or two parts of 1-64 characters [a-z0-9-] with a /
    # between them. Nothing else gets into a file name.
    if ($profileName -cnotmatch '\A[a-z0-9-]{1,64}(/[a-z0-9-]{1,64})?\z') {
        Fail "${profileFrom}: a participant name is expected, such as win/builder: 1-64 characters [a-z0-9-], at most one /"
    }
    # DoNotVerify: the path is wanted also when the directory is not there yet.
    $profileDir = [Environment]::GetFolderPath('LocalApplicationData', 'DoNotVerify')
    if (-not $profileDir) { Fail 'the directory of the profiles is unknown: the home directory of this user is not set' }
    $profilesAt = Join-Path $profileDir 'wireroost'
    $cfg = Join-Path $profilesAt ($profileName.Replace('/', '_') + '.curl')
    if (-not (Test-Path -LiteralPath $cfg -PathType Leaf)) {
        Fail "cannot read the profile that $profileFrom names: $profilesAt has no such file, or it is not readable. Check the name, or run the setup command that wireroost add printed for this participant"
    }
} else {
    $cfg = $env:WIREROOST_CURL_CONFIG
    if (-not $cfg) { Fail 'no profile is selected: pass --profile NAME before the command (or set WIREROOST_PROFILE, or WIREROOST_CURL_CONFIG)' }
    if (-not (Test-Path -LiteralPath $cfg -PathType Leaf)) { Fail 'cannot read the curl profile: WIREROOST_CURL_CONFIG names no file that can be read' }
}
# The full path of the profile, for reading it here and for curl. A relative
# path is one in the current location of PowerShell, where the check above
# looked and where curl starts. The methods of .NET would look in the
# directory of the process, which is another one after a Set-Location in a
# session that calls this script. Messages show the path as it was given.
$cfgPath = (Resolve-Path -LiteralPath $cfg).ProviderPath
# A path in WIREROOST_CURL_CONFIG may lead to something that is not a regular
# file, such as a named pipe. What is read from there is gone, so the wrapper
# does not look into it and hands it to curl untouched, as it always did: the
# address then has to be in WIREROOST_URL. PowerShell does not tell such a
# file from a regular one, test does; on Windows a profile is taken for a file.
$regular = $true
if (-not $haveProfile -and $env:OS -ne 'Windows_NT') {
    try { & test -f $cfgPath; $regular = $LASTEXITCODE -eq 0 } catch { $regular = $true }
}

# The server address: WIREROOST_URL, else the line of the profile that starts
# with $urlMark. For curl that line is a comment. The address read from the
# file is checked before it is used: http:// or https://, then printable ASCII
# without spaces. The file is read by this script itself: its lines, the token
# among them, do not leave this process.
$urlMark = '# wireroost-url: '
$found = @()
if ($regular) {
    # Bytes and not ReadAllText: a byte order mark has to be seen, not skipped.
    try {
        $bytes = [System.IO.File]::ReadAllBytes($cfgPath)
        $text = $utf8.GetString($bytes)
    } catch {
        if ($haveProfile) { Fail "cannot read the profile that $profileFrom names: $profilesAt has no such file, or it is not readable. Check the name, or run the setup command that wireroost add printed for this participant" }
        Fail 'cannot read the curl profile: WIREROOST_CURL_CONFIG names no file that can be read'
    }
    # A text file has no zero byte, and what becomes of one differs: this
    # script, the versions of bash that run wireroost.sh and curl would each
    # read another line, another address among them.
    if ([Array]::IndexOf($bytes, [byte]0) -ge 0) {
        Fail "the profile contains a zero byte, as a file saved as UTF-16 does: save the file as UTF-8 without zero bytes: $cfg"
    }
    $bytes = $null
    if ($cmd -ceq 'doctor') {
        # The tokens in the profile, for Hide-Secrets. One that is too short is a
        # part of other words, and one with a character that no token has can
        # stand in the file in another way than it is sent: doctor does not go on
        # with such a token. In a comment neither matters.
        foreach ($line in ($text -split "`n")) {
            if ($line -cnotmatch '[Bb][Ee][Aa][Rr][Ee][Rr]["=: \t]+([^"'' \t\r]+)') { continue }
            $one = $Matches[1]
            if ($one -cmatch '\A[A-Za-z0-9._~+/=-]{12,}\z') { $script:secrets += $one }
            elseif ($line -cnotmatch '\A[ \t]*#') {
                Fail 'the token in the profile is not one that wireroost add makes: it is shorter than 12 characters or has characters that do not belong in a token. doctor cannot keep such a token out of what it prints: ask the owner of the server for a new one, and run the new setup command'
            }
        }
    }
    # A line that begins with the UTF-8 byte order mark is not accepted: curl
    # takes the mark for a part of an option name (it skips spaces and tabs
    # before it), and what it does then depends on its version: the line is
    # dropped, or the whole file is refused with an error of curl's own.
    # Editors on Windows put the mark at the start of a file; it gets into the
    # middle when two such files are joined.
    $mark = [string][char]0xFEFF
    $number = 0
    foreach ($line in ($text -split "`n")) {
        $number += 1
        if ($line.TrimStart(' ', "`t").StartsWith($mark, [StringComparison]::Ordinal)) {
            if ($number -eq 1 -and $line.StartsWith($mark, [StringComparison]::Ordinal)) {
                Fail "the profile starts with a UTF-8 byte order mark, which curl does not accept: save the file as UTF-8 without a byte order mark: $cfg"
            }
            Fail "line $number of the profile starts with a UTF-8 byte order mark, which curl does not accept: remove the mark: $cfg"
        }
        if ($line.StartsWith($urlMark, [StringComparison]::Ordinal)) { $found += $line.Substring($urlMark.Length) }
    }
}
$base = $env:WIREROOST_URL
if (-not $base) {
    if ($found.Count -eq 0) {
        if (-not $haveProfile) { Fail 'set WIREROOST_URL, for example http://roost.local:8080' }
        Fail "the profile $profileName has no server address: $cfg has no line '${urlMark}URL'. Set WIREROOST_URL, or run the setup command that wireroost add printed for this participant again"
    }
    if ($found.Count -ne 1) { Fail "the profile has more than one server address line ('${urlMark}URL'), leave one: $cfg" }
    $base = $found[0]
    if ($base.EndsWith("`r")) { $base = $base.Substring(0, $base.Length - 1) }
    if ($base -cnotmatch '\Ahttps?://[\x21-\x7E]+\z') {
        Fail "the server address in the profile is not valid: it must start with http:// or https:// and have no spaces or control characters: $cfg"
    }
}
$text = $null
$base = $base.TrimEnd('/')
$script:step = ''

# In Windows PowerShell the name curl is taken by an alias; what is needed is curl.exe.
$curl = 'curl'
if ($env:OS -eq 'Windows_NT') { $curl = 'curl.exe' }

$tmpOut = [System.IO.Path]::GetTempFileName()
$tmpIn = [System.IO.Path]::GetTempFileName()
# The headers of the answer to read: they tell about the page of a text answer.
$tmpHdr = [System.IO.Path]::GetTempFileName()

function Remove-Temp {
    Remove-Item -LiteralPath $tmpOut, $tmpIn, $tmpHdr -Force -ErrorAction SilentlyContinue
}

# Returns 0 on a 2xx answer, 2 when the server answered with an error and 1
# when there is no answer. The response body stays in $tmpOut. Only a real
# connection failure is reported as "server unreachable"; any other curl
# failure is named for what it is. $script:unsent is set when curl gave up
# before sending anything. $script:took is how long the request lasted, in
# seconds with a fraction, as curl measured it. $script:curlCode,
# $script:httpCode and $script:connected are what curl said for itself.
#
# With $script:curlLog set, the messages of curl go to that file and those of
# this function nowhere.
#
# Every request has a time limit: a server that takes the connection and then
# says nothing must not hold the caller for good. The connection has to be
# there in 15 seconds and the whole request done in $script:timeLimit; a caller
# that needs another limit (a wait, a large text) gives its own --max-time in
# $extra, where the last one counts.
$script:unsent = $false
$script:took = ''
$script:timeLimit = '60'
$script:curlLog = ''
function Invoke-Call([string]$method, [string]$path, [string[]]$extra) {
    $curlArgs = @()
    # Before the profile, about which curl may have something to say too.
    if ($script:curlLog) { $curlArgs += @('--stderr', $script:curlLog) }
    $curlArgs += @('-sS', '--config', $cfgPath, '--connect-timeout', '15', '--max-time', $script:timeLimit,
        '-X', $method, '-o', $tmpOut, '-w', '%{http_code} %{time_total} %{num_connects}')
    if ($extra) { $curlArgs += $extra }
    $curlArgs += "$base$path"
    $script:unsent = $false
    $out = & $curl @curlArgs
    $rc = $LASTEXITCODE
    $parts = @("$out".Trim() -split ' ')
    $code = $parts[0]
    $connects = ''
    if ($parts.Count -gt 1) { $connects = $parts[$parts.Count - 1] }
    $script:took = ''
    if ($parts.Count -gt 2) { $script:took = $parts[1] }
    $script:curlCode = [int]$rc; $script:httpCode = $code; $script:connected = $connects
    if ($rc -ne 0) {
        if ($rc -in @(5, 6, 7)) {
            $msg = "server $base is unreachable"
        } elseif ($rc -eq 28) {
            # curl uses one code for "could not connect in time" and "connected,
            # but no answer in time"; only the first means the server is away.
            if ($connects -eq '' -or $connects -eq '0') {
                $msg = "server $base is unreachable: the connection was not established in the allotted time"
            } else {
                $msg = "server $base did not answer in the allotted time (the connection was established)"
            }
        } elseif ($rc -in @(1, 2, 3, 4)) {
            $script:unsent = $true
            $msg = "the request was not sent: curl rejected the call (code $rc, its message is above). Check the server address and the curl profile"
        } elseif ($rc -eq 26) {
            $script:unsent = $true
            # Code 26 is a read error: of the data to send and, in newer versions
            # of curl, also of a profile with a line curl does not accept.
            $msg = 'the request was not sent: curl could not read the data to send or the profile (code 26, its message is above)'
        } elseif ($rc -eq 23) {
            $msg = 'the server response could not be saved to the temporary file (curl code 23)'
        } elseif ($rc -in @(35, 51, 53, 54, 58, 59, 60, 66, 77, 80, 82, 83, 90, 91)) {
            $msg = "the secure connection to $base was not established: TLS error (curl code $rc, its message is above)"
        } elseif ($rc -in @(18, 52, 55, 56, 92)) {
            $msg = "the connection to server $base broke before a response arrived (curl code $rc)"
        } else {
            $msg = "curl failed (code $rc, its message is above); no server response was received"
        }
        if (-not $script:curlLog) { [Console]::Error.WriteLine("wireroost: $msg") }
        return 1
    }
    if ("$code" -match '^2\d\d$') { return 0 }
    if ($script:curlLog) { return 2 }
    [Console]::Error.WriteLine("wireroost: HTTP $code")
    [Console]::Error.WriteLine((Get-Body))
    return 2
}

# The standard input as it is, for the body of a request. It is not read as
# text: bytes that are not UTF-8 would be replaced and sent, and the server
# refuses them, as it should. Only a byte order mark at the start is left out:
# Windows PowerShell puts one before what it pipes into a program.
function Save-Input {
    $in = [Console]::OpenStandardInput()
    $read = New-Object System.IO.MemoryStream
    $in.CopyTo($read)
    $bytes = $read.ToArray()
    $start = 0
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) { $start = 3 }
    $file = [System.IO.File]::Create($tmpIn)
    try { $file.Write($bytes, $start, $bytes.Length - $start) } finally { $file.Dispose() }
}

function Get-Body {
    return [System.IO.File]::ReadAllText($tmpOut, $utf8)
}

# [Console]::Out silently swallows the error of a closed pipe, but read must know
# whether the output took the page. So with redirected output the write goes
# straight to the standard output handle. If it cannot be opened,
# [Console]::Out is used, as before.
function Open-RawStdout {
    try {
        if (-not [Console]::IsOutputRedirected) { return $null }
        if ($env:OS -eq 'Windows_NT') {
            Add-Type -Namespace WireRoost -Name Native -MemberDefinition '[DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GetStdHandle(int nStdHandle);'
            $handle = [WireRoost.Native]::GetStdHandle(-11)
        } else {
            $handle = [IntPtr]1
        }
        $safe = New-Object Microsoft.Win32.SafeHandles.SafeFileHandle($handle, $false)
        return New-Object System.IO.FileStream($safe, [System.IO.FileAccess]::Write)
    } catch {
        return $null
    }
}
$rawOut = Open-RawStdout
$script:writeFailed = $false

# Prints the response body. If the output did not take all of it, sets $script:writeFailed.
function Write-Body([switch]$NoNewline) {
    $body = Get-Body
    if (-not $NoNewline) { $body += [Environment]::NewLine }
    try {
        if ($null -ne $rawOut) {
            # The bytes as they came: read as text, they would lose a byte
            # order mark at their start.
            if ($NoNewline) { $bytes = [System.IO.File]::ReadAllBytes($tmpOut) } else { $bytes = $utf8.GetBytes($body) }
            $rawOut.Write($bytes, 0, $bytes.Length)
            $rawOut.Flush()
        } else {
            [Console]::Out.Write($body)
            [Console]::Out.Flush()
        }
    } catch {
        $script:writeFailed = $true
    }
}

# Prints lines of this script, ended the way the server ends its lines.
function Write-Lines([string[]]$lines) {
    $text = ($lines -join "`n") + "`n"
    try {
        if ($null -ne $rawOut) {
            $bytes = $utf8.GetBytes($text)
            $rawOut.Write($bytes, 0, $bytes.Length)
            $rawOut.Flush()
        } else {
            [Console]::Out.Write($text)
            [Console]::Out.Flush()
        }
    } catch {
        $script:writeFailed = $true
    }
}

# Prints the answer of a command in the form that was asked for. JSON comes
# without a line end and gets one here; text has its own.
function Write-Answer {
    if ($script:json) { Write-Body } else { Write-Body -NoNewline }
}

# What the headers of a text page say about it: first and last (the IDs at
# the ends of the page, $null when it has no messages), more, cut, skipped
# (the three numbers of the note about a first read, or $null), and paged,
# which is $true when the headers of a page were there at all. A value that
# is not a plain decimal number is taken as absent. The names are matched in
# any letter case; if the answer came in several parts (a proxy may send an
# interim one first), the last part counts.
function Get-PageHeaders {
    $numbers = @{}
    $page = @{ paged = $false; more = $false; cut = $false }
    foreach ($line in ([System.IO.File]::ReadAllText($tmpHdr, $utf8) -split "`n")) {
        if ($line.EndsWith("`r")) { $line = $line.Substring(0, $line.Length - 1) }
        if ($line.StartsWith('HTTP/', [StringComparison]::Ordinal)) {
            $numbers = @{}
            $page = @{ paged = $false; more = $false; cut = $false }
            continue
        }
        if ($line -cnotmatch '\A[Xx]-[^:]*:') { continue }
        $at = $line.IndexOf(':')
        $name = $line.Substring(0, $at).ToLowerInvariant()
        $value = $line.Substring($at + 1).Trim(' ')
        if ($name -ceq 'x-wireroost-has-more') {
            $page.paged = $true
            if ($value -ceq 'true') { $page.more = $true }
        } elseif ($name -ceq 'x-wireroost-truncated') {
            if ($value -ceq 'true') { $page.cut = $true }
        } elseif ($name -cin @('x-wireroost-first-id', 'x-wireroost-last-id', 'x-wireroost-skipped-count',
                'x-wireroost-skipped-to-you', 'x-wireroost-skipped-before')) {
            if ($value -cmatch '\A(0|[1-9][0-9]{0,18})\z') { $numbers[$name] = $value }
        }
    }
    $page.first = $null; $page.last = $null; $page.skipped = $null
    # Both ends of the page or neither.
    if ($numbers.ContainsKey('x-wireroost-first-id') -and $numbers.ContainsKey('x-wireroost-last-id')) {
        $page.first = $numbers['x-wireroost-first-id']; $page.last = $numbers['x-wireroost-last-id']
    }
    if ($numbers.ContainsKey('x-wireroost-skipped-count') -and $numbers.ContainsKey('x-wireroost-skipped-to-you') -and
            $numbers.ContainsKey('x-wireroost-skipped-before')) {
        $page.skipped = @($numbers['x-wireroost-skipped-count'], $numbers['x-wireroost-skipped-to-you'],
            $numbers['x-wireroost-skipped-before'])
    }
    return $page
}

# What the headers of a download say about the file: name and sum (its
# SHA-256), either '' when it is not there or is not in the form the server
# gives it. As in Get-PageHeaders, the last part of the answer counts.
#
# The name was chosen by whoever sent the file. The server made it a safe one,
# and it is looked at once more here, where it becomes the name of a file: no
# directory, nothing hidden, no option of a command, no control character, and
# no colon, which on Windows names a drive or a stream of another file.
function Get-FileHeaders {
    $file = @{ name = ''; sum = '' }
    foreach ($line in ([System.IO.File]::ReadAllText($tmpHdr, $utf8) -split "`n")) {
        if ($line.EndsWith("`r")) { $line = $line.Substring(0, $line.Length - 1) }
        if ($line.StartsWith('HTTP/', [StringComparison]::Ordinal)) { $file = @{ name = ''; sum = '' }; continue }
        $at = $line.IndexOf(':')
        if ($at -lt 0) { continue }
        $name = $line.Substring(0, $at).ToLowerInvariant()
        $value = $line.Substring($at + 1).Trim(' ')
        if ($name -ceq 'content-disposition') {
            # Only what the server leaves as it is, and whole %XX.
            if ($value -cmatch "filename\*=UTF-8''((?:[A-Za-z0-9._~-]|%[0-9A-F][0-9A-F])+)\z") {
                $file.name = [Uri]::UnescapeDataString($Matches[1])
            }
        } elseif ($name -ceq 'x-wireroost-sha256') {
            if ($value -cmatch '\A[0-9a-f]{64}\z') { $file.sum = $value }
        }
    }
    if ($file.name -cmatch '\A[.-]|[/\\:\x00-\x1F\x7F]' -or $utf8.GetByteCount($file.name) -gt 255) { $file.name = '' }
    return $file
}

# Whether anything is at this path, a link that leads nowhere included.
function Test-Taken([string]$path) {
    return $null -ne (Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue)
}

# Writes the answer to a file that is made anew or not at all, through what was
# opened then. Returns 0, 1 when the file could not be made, or 2 when it could
# not be written; then it is removed again.
function Write-New([string]$path) {
    try {
        $to = [System.IO.File]::Open($path, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write)
    } catch { return 1 }
    $written = $true
    try {
        $from = [System.IO.File]::OpenRead($tmpOut)
        try { $from.CopyTo($to); $to.Flush() } finally { $from.Dispose() }
    } catch { $written = $false } finally { try { $to.Dispose() } catch { $written = $false } }
    if ($written) { return 0 }
    Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    return 2
}

# Has the process remove these files and end, with 128 plus the number of the
# signal, when it is told to end (outside Windows, where there are no signals).
# Only a process that was started for this call: another one has its own ways.
# PowerShell runs nothing of a script then, and a script block cannot run on
# the thread that gets the signal, so what is to be done is put together as an
# expression of .NET. Returns what has to be disposed of to end this.
function Watch-Signals([string[]]$files) {
    if (-not $script:ownProcess) { return }
    if (-not ('System.Runtime.InteropServices.PosixSignalRegistration' -as [type]) -or [System.IO.Path]::DirectorySeparatorChar -ne '/') { return }
    $make = [System.Linq.Expressions.Expression]
    $delete = [System.IO.File].GetMethod('Delete', [type[]]@([string]))
    foreach ($signal in @(@('SIGHUP', 1), @('SIGQUIT', 3), @('SIGTERM', 15))) {
        $steps = @($files | ForEach-Object { $make::Call($delete, $make::Constant($_)) })
        $steps += $make::Call([Environment].GetMethod('Exit'), $make::Constant([int](128 + $signal[1])))
        $context = [System.Linq.Expressions.ParameterExpression[]]@($make::Parameter([System.Runtime.InteropServices.PosixSignalContext]))
        $handler = $make::Lambda([Action[System.Runtime.InteropServices.PosixSignalContext]], $make::Block([System.Linq.Expressions.Expression[]]$steps), $context).Compile()
        [System.Runtime.InteropServices.PosixSignalRegistration]::Create($signal[0], $handler)
    }
}

# Gives a file its name when nothing has that name; $false when it could not.
# On Windows that is one step of the system. Elsewhere .NET looks first and
# renames then, which would replace a file that appears in between; link makes
# a second name in one step, and only when nothing has it. ln does so with -T
# (in Linux), without which it would put a name into a directory that has
# appeared there. $script:noLink tells that there is no program link.
$script:noLink = $false
function Move-New([string]$from, [string]$to) {
    if ([System.IO.Path]::DirectorySeparatorChar -ne '/') {
        try { [System.IO.File]::Move($from, $to); return $true } catch { return $false }
    }
    $script:noLink = -not (Get-Command 'link' -CommandType Application -ErrorAction SilentlyContinue)
    try {
        if ($script:noLink) { $null = & ln -T $from $to 2>&1 } else { $null = & link $from $to 2>&1 }
        return ($LASTEXITCODE -eq 0)
    } catch { return $false }
}

function Stop-With([int]$code) {
    Remove-Temp
    Exit-With $code
}

# A name that starts with - is not taken for a chat name, though the server
# allows such a name: in "wait --keep" or "send --to NAME TEXT" the chat was
# left out, and the flag must not become the chat.
function Test-Chat([string]$chat) {
    if ($chat.StartsWith('-', [StringComparison]::Ordinal)) {
        Remove-Temp
        Fail "${cmd}: the chat name comes first, and $chat is a flag, not a chat name (a name that starts with - is not accepted here)"
    }
    if ($chat -cnotmatch '\A[a-z0-9-]{1,64}\z') {
        Remove-Temp
        Fail 'chat name: 1-64 characters from [a-z0-9-]'
    }
}

# Prints the answer and ends the script with code 4 if the output did not
# take all of it: the caller of the wrapper then has no answer, and a zero
# exit code would say that it has. (read and wait have more to say in that
# case and do it themselves.)
function Show-Answer([switch]$Raw) {
    if ($Raw) { Write-Body -NoNewline } else { Write-Answer }
    if ($script:writeFailed) {
        [Console]::Error.WriteLine('wireroost: the answer could not be written to the output')
        Stop-With 4
    }
}

# $a <= $b for decimal strings without leading zeros. Compared as text, so
# values longer than a machine word are handled too.
function Test-Le([string]$a, [string]$b) {
    if ($a.Length -ne $b.Length) { return $a.Length -lt $b.Length }
    return [string]::CompareOrdinal($a, $b) -le 0
}

# Returns $value as a base-10 integer in $min..$max, as text without leading
# zeros ("08" is 8). No [int] casts here: they fail on long values. A bad value
# ends the script with code 2, before any request.
$maxId = '9223372036854775807'
function Get-Int([string]$name, [string]$value, [string]$min, [string]$max) {
    if ($value -cmatch '\A[0-9]+\z') {
        $v = $value.TrimStart('0')
        if ($v -eq '') { $v = '0' }
        if ((Test-Le $min $v) -and (Test-Le $v $max)) { return $v }
    }
    Remove-Temp
    [Console]::Error.WriteLine("wireroost: ${name}: must be an integer from $min to $max")
    Exit-With 2
}

function Get-Id([string]$name, [string]$value) { return Get-Int $name $value '0' $maxId }
function Get-Bytes([string]$name, [string]$value) { return Get-Int $name $value '16384' '65536' }

# A time in seconds with a fraction, as curl prints it ("120.034512"), in whole
# milliseconds. What is not such a number counts as 0.
function Get-Millis([string]$time) {
    if ($time -cmatch '\A([0-9]{0,9})(?:[^0-9]([0-9]*))?\z') {
        $whole = "$($Matches[1])"; $frac = "$($Matches[2])"
        if ($whole + $frac -ne '') {
            if ($whole -eq '') { $whole = '0' }
            return [int64]$whole * 1000 + [int64](($frac + '000').Substring(0, 3))
        }
    }
    return [int64]0
}

# The value of a flag: the next argument. Without it the call stops with an error.
function Get-Value([string]$flag, [int]$i) {
    if ($i + 1 -ge $rest.Count) {
        Remove-Temp
        Fail "${flag}: requires a value"
    }
    return [string]$rest[$i + 1]
}

# The value of a numeric flag. A missing one is an empty string, so it is
# reported like any other bad number.
function Get-Raw([int]$i) {
    if ($i + 1 -ge $rest.Count) { return '' }
    return [string]$rest[$i + 1]
}

function Join-Query([string[]]$parts) {
    if ($parts.Count -eq 0) { return '' }
    return '?' + ($parts -join '&')
}

# A time as the server writes it (2027-01-31T08:15:00Z), or the time now, in
# seconds since 1970; $null for what is not such a time or for a day that does
# not exist.
function Get-Epoch([string]$time) {
    $at = [DateTime]::UtcNow
    if ($time -cne 'now') {
        $invariant = [Globalization.CultureInfo]::InvariantCulture
        $style = [Globalization.DateTimeStyles]'AssumeUniversal, AdjustToUniversal'
        $at = [DateTime]::MinValue
        # Newer versions of .NET take 24:00:00 for the end of the day.
        if ($time -cmatch 'T24') { return $null }
        if (-not [DateTime]::TryParseExact($time, 'yyyy-MM-ddTHH:mm:ssZ', $invariant, $style, [ref]$at)) { return $null }
    }
    $start = New-Object DateTime(1970, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
    if ($at -lt $start) { return $null }
    return [int64][Math]::Floor(($at - $start).TotalSeconds)
}

# Who besides the user of this process can read or change the profile: '' when
# nobody can. On Windows the system and the administrators do not count, who can
# open any file there; elsewhere it is what the mode of the file says.
function Get-OtherReaders([string]$path) {
    if ($env:OS -ne 'Windows_NT') {
        $mode = "$(& ls -ldL -- $path)" -creplace '\s.*\z', ''
        if ($mode -cmatch '\A.{4}------') { return '' }
        return $mode
    }
    $file = New-Object System.IO.FileInfo($path)
    # A method of the file in Windows PowerShell, a function beside it in PowerShell 7.
    if ($file | Get-Member -Name GetAccessControl -MemberType Method) { $access = $file.GetAccessControl() }
    else { $access = [System.IO.FileSystemAclExtensions]::GetAccessControl($file) }
    $may = @([Security.Principal.WindowsIdentity]::GetCurrent().User.Value, 'S-1-5-18', 'S-1-5-32-544')
    $others = @()
    foreach ($rule in $access.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        $sid = $rule.IdentityReference.Value
        if ($rule.AccessControlType -ne 'Allow' -or $may -ccontains $sid) { continue }
        try { $others += $rule.IdentityReference.Translate([Security.Principal.NTAccount]).Value } catch { $others += $sid }
    }
    return (@($others | Select-Object -Unique) -join ', ')
}

# The seconds a request that does not wait for messages may last:
# $script:timeLimit for a short one, $longLimit for one that may carry a text of
# a megabyte. WIREROOST_TIMEOUT sets both.
$longLimit = '300'
if ($env:WIREROOST_TIMEOUT) {
    $script:timeLimit = Get-Int 'WIREROOST_TIMEOUT' $env:WIREROOST_TIMEOUT '1' '3600'
    $longLimit = $script:timeLimit
}

switch -CaseSensitive ($cmd) {
    'help' {
        $rc = Invoke-Call 'GET' '/help' @()
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer -Raw
    }
    'chats' {
        $rc = Invoke-Call 'GET' "/chats$(Join-Query @(Get-Form))" @()
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    'agents' {
        $rc = Invoke-Call 'GET' "/agents$(Join-Query @(Get-Form))" @()
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    { $_ -cin @('read', 'wait') } {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        $chat = $rest[0]; Test-Chat $chat
        $waiting = $cmd -ceq 'wait'
        $wait = '0'; $total = '600'; $keep = $false; $limit = $null; $start = $null
        $maxBytes = $env:WIREROOST_MAX_BYTES; $maxBytesName = 'WIREROOST_MAX_BYTES'
        if (-not $maxBytes) { $maxBytes = '16384' }
        $i = 1
        while ($i -lt $rest.Count) {
            # Flags are matched by case, as wireroost.sh matches them.
            switch -CaseSensitive ($rest[$i]) {
                '--wait' {
                    if ($waiting) { Remove-Temp; Fail "${cmd}: unexpected argument $($rest[$i])" }
                    $wait = Get-Int '--wait' (Get-Raw $i) '0' '120'; $i += 2
                }
                '--timeout' {
                    if (-not $waiting) { Remove-Temp; Fail "${cmd}: unexpected argument $($rest[$i])" }
                    $total = Get-Int '--timeout' (Get-Raw $i) '0' '86400'; $i += 2
                }
                '--limit' { $limit = Get-Int '--limit' (Get-Raw $i) '1' '50'; $i += 2 }
                '--max-bytes' { $maxBytesName = '--max-bytes'; $maxBytes = Get-Bytes '--max-bytes' (Get-Raw $i); $i += 2 }
                '--start-at' {
                    $start = Get-Value '--start-at' $i
                    if ($start -cnotin @('tail', 'start', 'end')) { Remove-Temp; Fail '--start-at: tail, start or end' }
                    $i += 2
                }
                '--keep' { $keep = $true; $i += 1 }
                '--json' { $script:json = $true; $i += 1 }
                default { Remove-Temp; Fail "${cmd}: unexpected argument $($rest[$i])" }
            }
        }
        $maxBytes = Get-Bytes $maxBytesName $maxBytes
        # The longest one request of wait lasts: what the server allows, or less.
        $slice = '120'
        if ($waiting) {
            if ($env:WIREROOST_WAIT_SLICE) { $slice = $env:WIREROOST_WAIT_SLICE }
            $slice = Get-Int 'WIREROOST_WAIT_SLICE' $slice '1' '120'
        }
        # read is one request for new messages. wait is the same request again
        # and again, each for the seconds that are left but no longer than a
        # slice, until a page has messages or the time is out. The answer that
        # ends the loop is then handled below exactly as the answer of read is.
        # Any error ends the wait at once: no retries.
        #
        # The time left is counted in milliseconds from what curl measured for
        # each request. curl uses a clock that does not move when the clock of
        # the machine is set. A request that came back with nothing counts for
        # at least the seconds it asked for, so the number of requests is
        # bounded even if something answers at once.
        #
        # --start-at goes with the first request. The server writes the position
        # of a reader on the first request for a chat, a chat without messages
        # too, and every later request goes on from that position, so start_at
        # no longer matters. It would matter only if the position were lost on
        # the way (the chat deleted, the server restarted while its disk was
        # full): for that case a later request never says end, which would skip
        # what was posted since the wait began, but tail.
        $left = [int64]$total * 1000; $asked = $start
        while ($true) {
            $sec = [int64]$wait
            if ($waiting) { $sec = [Math]::Min([int64][Math]::Floor(($left + 999) / 1000), [int64]$slice) }
            $q = @("wait=$sec", "max_bytes=$maxBytes")
            if ($null -ne $limit) { $q += "limit=$limit" }
            if ($null -ne $asked) { $q += "start_at=$asked" }
            $q += @(Get-Form)
            $extra = @('--max-time', "$($sec + 15)")
            # The text of a page is its messages alone: a message cannot say where
            # the page ends. What the page has besides them comes in the headers.
            if (-not $script:json) { $extra += @('-D', $tmpHdr) }
            $rc = Invoke-Call 'GET' "/c/$chat/new$(Join-Query $q)" $extra
            if ($rc -ne 0) { Stop-With $rc }
            # What the page says about itself: $last is $null when it has no messages,
            # $before is the ID that the history hint names, $skipped is $null or the
            # three numbers of the note about a first read. $empty is $true when the
            # answer is a whole page that has no messages.
            $paged = $true
            if ($script:json) {
                $page = (Get-Body) | ConvertFrom-Json
                $messages = @($page.messages)
                $last = $page.last_id
                $before = ''
                if ($messages.Count -gt 0) { $before = "$($messages[0].id - 1)" }
                $skipped = $null
                if ($null -ne $page.skipped) { $skipped = @($page.skipped.count, $page.skipped.to_you, $page.skipped.before) }
                $cut = @($messages | Where-Object { $_.truncated }).Count -gt 0
                $more = [bool]$page.has_more
                $empty = $messages.Count -eq 0
            } else {
                $page = Get-PageHeaders
                $paged = $page.paged
                $last = $page.last
                $before = ''
                if ($null -ne $page.first) { $before = "$([decimal]$page.first - 1)" }
                $skipped = $page.skipped
                $cut = $page.cut
                $more = $page.more
                # A page with messages begins with the line of the first one, and its
                # headers must name its two ends: the last ID is what gets acknowledged.
                # Without them the headers count as lost, however many of the others came.
                if ($null -eq $last -and (Get-Body).StartsWith('#', [StringComparison]::Ordinal)) { $paged = $false }
                $empty = $paged -and $null -eq $last
            }
            if (-not $waiting -or -not $empty) { break }
            $ms = Get-Millis $script:took
            if ($ms -lt $sec * 1000) { $ms = $sec * 1000 }
            $left -= $ms
            if ($left -le 0) { break }
            if ($asked -ceq 'end') { $asked = 'tail' }
        }
        # The acknowledgement goes only after the page is successfully written to the output.
        Write-Answer
        if ($script:writeFailed) {
            [Console]::Error.WriteLine('wireroost: the page could not be written to the output; it is not acknowledged and will come again')
            Stop-With 4
        }
        if (-not $paged) {
            [Console]::Error.WriteLine('wireroost: the answer came without the X-WireRoost headers that tell where the page ends, so nothing is acknowledged: the messages will come again. Something between this machine and the server removes them; read with --json until that is fixed')
            Stop-With 3
        }
        if ($null -ne $skipped) {
            [Console]::Error.WriteLine("wireroost: this is your first read of this chat, earlier messages are not shown: $($skipped[0]) (addressed to you: $($skipped[1])). To see them: wireroost.ps1 history $chat --before $($skipped[2])")
        }
        if ($cut) {
            [Console]::Error.WriteLine("wireroost: long messages are shown as their beginning (truncated). Full text: wireroost.ps1 get $chat ID")
        }
        if ($null -ne $last -and -not $keep) {
            $rc = Invoke-Call 'POST' "/c/$chat/ack?id=$last" @()
            if ($rc -eq 0) {
                [Console]::Error.WriteLine("wireroost: acknowledged up to ID $last. If the output was cut off, these messages are in the history: wireroost.ps1 history $chat --after $before")
            } else {
                [Console]::Error.WriteLine('wireroost: messages were returned but not acknowledged: they will come again')
                Stop-With 3
            }
        } elseif ($null -ne $last) {
            [Console]::Error.WriteLine("wireroost: not acknowledged (--keep). After processing: wireroost.ps1 ack $chat $last")
        }
        if ($more) { [Console]::Error.WriteLine('wireroost: there are more messages, repeat read') }
    }
    'inbox' {
        $wait = '0'; $q = @()
        $i = 0
        while ($i -lt $rest.Count) {
            # Flags are matched by case, as wireroost.sh matches them.
            switch -CaseSensitive ($rest[$i]) {
                '--wait' { $wait = Get-Int '--wait' (Get-Raw $i) '0' '120'; $i += 2 }
                '--to-me' { $q = @('to_me=true'); $i += 1 }
                '--json' { $script:json = $true; $i += 1 }
                default { Remove-Temp; Fail "inbox: unexpected argument $($rest[$i])" }
            }
        }
        # Nothing is acknowledged here: the answer is a summary, not the messages.
        $q = @("wait=$wait") + $q + @(Get-Form)
        $rc = Invoke-Call 'GET' "/inbox$(Join-Query $q)" @('--max-time', "$([int]$wait + 15)")
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    # attach is send with a file: the same flags and the same text, but for
    # --file and for the text that may be left out.
    { $_ -cin @('send', 'attach') } {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        $chat = $rest[0]; Test-Chat $chat
        $q = @(); $key = ''; $file = ''; $text = $null; $fromInput = $false
        $keyRule = '--key: from 1 to 200 characters of printable ASCII, no " and no \, and not spaces alone'
        $twice = "${cmd}: the text is given twice; put it in quotes"
        $attaching = $cmd -ceq 'attach'
        $orFile = ', or use --file or the standard input'
        $i = 1
        if ($attaching) {
            $orFile = ', or use the standard input'
            $upload = Get-Raw 0
            if (-not $upload) { Remove-Temp; Fail 'attach: the file comes after the chat name' }
            if ($upload.StartsWith('-', [StringComparison]::Ordinal)) {
                Remove-Temp
                Fail "attach: the file comes after the chat name, and $upload is a flag, not a file. For a file whose name starts with -, write ./$upload"
            }
            if (Test-Path -LiteralPath $upload -PathType Container) {
                Remove-Temp; Fail "attach: $upload is a directory: pack it into one file first"
            }
            if (-not (Test-Path -LiteralPath $upload -PathType Leaf)) { Remove-Temp; Fail "cannot read the file: $upload" }
            $uploadPath = (Resolve-Path -LiteralPath $upload).ProviderPath
            $name = [System.IO.Path]::GetFileName($uploadPath)
            if ($env:OS -ne 'Windows_NT') { $name = $upload -creplace '\A.*/', '' }
            try {
                $probe = [System.IO.File]::OpenRead($uploadPath)
                $empty = $probe.CanSeek -and $probe.Length -eq 0
                $probe.Dispose()
            } catch { Remove-Temp; Fail "cannot read the file: $upload" }
            if ($empty) { Remove-Temp; Fail "attach: the file is empty: $upload" }
            $i = 2
        }
        while ($i -lt $rest.Count) {
            # Flags are matched by case, as wireroost.sh matches them.
            $a = $rest[$i]
            if ($a -ceq '--to') {
                $v = Get-Value '--to' $i
                if ($v -cnotmatch '\A[a-z0-9/-]+\z') { Remove-Temp; Fail '--to: a participant such as win/builder, characters [a-z0-9-] and /' }
                $q += "to=$($v -replace '/', '%2F')"; $i += 2
            } elseif ($a -ceq '--type') {
                $v = Get-Value '--type' $i
                if ($v -cnotmatch '\A[a-z]+\z') { Remove-Temp; Fail '--type: message, request, response, status, result or error' }
                $q += "type=$v"; $i += 2
            } elseif ($a -ceq '--reply-to') {
                $v = Get-Id '--reply-to' (Get-Raw $i); $q += "reply_to=$v"; $i += 2
            } elseif ($a -ceq '--ack') {
                $v = Get-Id '--ack' (Get-Raw $i); $q += "ack=$v"; $i += 2
            } elseif ($a -ceq '--key') {
                $key = Get-Value '--key' $i
                # The key goes to curl as an argument. Windows PowerShell 5.1
                # passes an argument on without escaping it, so a quote in the
                # key, or a backslash at its end, would begin other arguments of
                # curl: other headers, another address for the token. Neither
                # character is accepted, though the server would take them.
                # Spaces alone are no key: curl sends no header for them.
                if ($key -cnotmatch '\A[\x20-\x7E]{1,200}\z' -or $key -cmatch '["\\]' -or $key.Trim(' ') -eq '') {
                    Remove-Temp; Fail $keyRule
                }
                $i += 2
            } elseif ($attaching -and $a -ceq '--name') {
                $name = Get-Value '--name' $i
                if (-not $name) { Remove-Temp; Fail '--name: requires a file name' }
                $i += 2
            } elseif (-not $attaching -and $a -ceq '--file') {
                $file = Get-Value '--file' $i
                if (-not $file) { Remove-Temp; Fail '--file: requires a file path' }
                $i += 2
            } elseif ($a -ceq '--json') {
                $script:json = $true; $i += 1
            } elseif ($a -cin @('-h', '--help')) {
                Remove-Temp; Show-Usage; Exit-With 0
            } elseif ($a -ceq '--') {
                # What follows is the text, whatever it begins with.
                if ($i + 1 -ge $rest.Count) { Remove-Temp; Fail "${cmd}: -- is followed by the text" }
                if ($null -ne $text -or $i + 2 -lt $rest.Count) { Remove-Temp; Fail $twice }
                $text = $rest[$i + 1]; $i += 2
            } elseif ($a.StartsWith('--', [StringComparison]::Ordinal)) {
                # Not sent as a text: a mistyped flag, or one of another command,
                # would become a message for everyone in the chat.
                Remove-Temp
                Fail "${cmd}: unknown flag $a. To send a text that starts with --, put -- before it$orFile"
            } else {
                if ($null -ne $text) { Remove-Temp; Fail $twice }
                if ($a -ceq '-') { $text = ''; $fromInput = $true } else { $text = $a }
                $i += 1
            }
        }
        $source = $tmpIn
        if ($attaching) {
            $q += "name=$([Uri]::EscapeDataString($name))"
            if ($null -eq $text) {
                $source = $uploadPath
            } else {
                # The text goes first and the file after it, with the length of the
                # text among the parameters: that tells the two apart.
                if ($fromInput) { Save-Input } else { [System.IO.File]::WriteAllText($tmpIn, $text, $utf8) }
                $bytes = (New-Object System.IO.FileInfo($tmpIn)).Length
                if ($bytes -eq 0) { Remove-Temp; Fail 'attach: the text is empty; leave it out to send the file alone' }
                $q += "text_bytes=$bytes"
                try {
                    $to = [System.IO.File]::Open($tmpIn, [System.IO.FileMode]::Append)
                    try {
                        $from = [System.IO.File]::OpenRead($uploadPath)
                        try { $from.CopyTo($to) } finally { $from.Dispose() }
                    } finally { $to.Dispose() }
                } catch { Remove-Temp; Fail "attach: the file could not be copied to a temporary one: $upload" }
            }
        } elseif ($file) {
            if ($null -ne $text) { Remove-Temp; Fail 'send: the text is given twice, as an argument and with --file' }
            if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { Remove-Temp; Fail "cannot read the file: $file" }
            $source = (Resolve-Path -LiteralPath $file).ProviderPath
        } else {
            if ($null -eq $text) {
                # Without a text the standard input is the text, as it always was.
                # At a terminal that is a call that sits and waits for typing, which
                # an agent takes for a hang: there the text has to be asked for with -.
                if (-not [Console]::IsInputRedirected) {
                    Remove-Temp; Fail 'send: no text. Give TEXT, --file PATH, or - to read the text from the standard input'
                }
                $fromInput = $true
            }
            # The body is sent from a file in UTF-8 without a BOM, so the console encoding does not affect it.
            if ($fromInput) { Save-Input } else { [System.IO.File]::WriteAllText($tmpIn, $text, $utf8) }
        }
        $ownKey = [bool]$key
        if (-not $key) { $key = 'as-' + [Guid]::NewGuid().ToString('N') }
        # A request that timed out is not tried again: the time to begin retries
        # ends when the time of one request does.
        $to = "/c/$chat"; $content = 'text/plain; charset=utf-8'
        if ($attaching) { $to = "/c/$chat/attachments"; $content = 'application/octet-stream' }
        $extra = @('-H', "Idempotency-Key: $key", '-H', "Content-Type: $content",
            '--max-time', $longLimit, '--retry', '3', '--retry-delay', '2', '--retry-max-time', $longLimit,
            '--data-binary', "@$source")
        $q += @(Get-Form)
        $rc = Invoke-Call 'POST' "$to$(Join-Query $q)" $extra
        if ($rc -ne 0) {
            # If the outcome is unknown or the server refused, the same key allows a retry without a duplicate.
            if ($rc -eq 1 -and -not $script:unsent) { [Console]::Error.WriteLine('wireroost: it is unknown whether the message arrived') }
            [Console]::Error.WriteLine("wireroost: to repeat this send without a duplicate, add --key $key")
            Stop-With $rc
        }
        Write-Answer
        if ($script:writeFailed) {
            [Console]::Error.WriteLine('wireroost: the message was sent, but the answer with its ID could not be written to the output')
            [Console]::Error.WriteLine("wireroost: to repeat this send without a duplicate, add --key $key")
            Stop-With 4
        }
        if (-not $ownKey) { [Console]::Error.WriteLine("wireroost: the key of this send: $key") }
    }
    'attachments' {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        $chat = $rest[0]; Test-Chat $chat
        $q = @()
        $i = 1
        while ($i -lt $rest.Count) {
            switch -CaseSensitive ($rest[$i]) {
                '--before' { $v = Get-Id '--before' (Get-Raw $i); $q += "before=$v"; $i += 2 }
                '--limit' { $v = Get-Int '--limit' (Get-Raw $i) '1' '50'; $q += "limit=$v"; $i += 2 }
                '--json' { $script:json = $true; $i += 1 }
                default { Remove-Temp; Fail "attachments: unexpected argument $($rest[$i])" }
            }
        }
        $q += @(Get-Form)
        $rc = Invoke-Call 'GET' "/c/$chat/attachments$(Join-Query $q)" @()
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    'download' {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        $chat = $rest[0]; Test-Chat $chat; $id = Get-Id 'ID' (Get-Raw 0)
        $target = ''; $unverified = $false
        $i = 2
        while ($i -lt $rest.Count) {
            switch -CaseSensitive ($rest[$i]) {
                '--unverified' { $unverified = $true; $i += 1 }
                '--output' {
                    $target = Get-Value '--output' $i
                    if (-not $target) { Remove-Temp; Fail '--output: requires a path' }
                    if ($target.StartsWith('-', [StringComparison]::Ordinal)) {
                        Remove-Temp; Fail "--output: a path is expected, and $target reads as a flag: write ./$target"
                    }
                    $i += 2
                }
                '--json' { $i += 1 }
                default { Remove-Temp; Fail "download: unexpected argument $($rest[$i])" }
            }
        }
        $isTaken = 'already exists, and download overwrites nothing: name another path with --output'
        $inside = $target -and (Test-Path -LiteralPath $target -PathType Container)
        if ($target -and -not $inside -and (Test-Taken $target)) { Remove-Temp; Fail "$target $isTaken" }
        $rc = Invoke-Call 'GET' "/c/$chat/attachments/$id" @('--max-time', $longLimit, '-D', $tmpHdr)
        if ($rc -ne 0) { Stop-With $rc }
        $file = Get-FileHeaders
        $name = $file.name
        if (-not $name) { $name = "attachment-$id" }
        if (-not $target) {
            $target = $name
        } elseif ($inside) {
            $slash = [string][System.IO.Path]::DirectorySeparatorChar
            if ($target.EndsWith('/') -or $target.EndsWith($slash)) { $target = $target.Substring(0, $target.Length - 1) }
            $target = $target + $slash + $name
        }
        $hash = [System.Security.Cryptography.SHA256]::Create()
        $from = [System.IO.File]::OpenRead($tmpOut)
        try { $size = $from.Length; $actual = -join ($hash.ComputeHash($from) | ForEach-Object { $_.ToString('x2') }) } finally { $from.Dispose(); $hash.Dispose() }
        $checked = 'verified'
        if (-not $file.sum) {
            $why = 'the answer has no SHA-256 to compare it with'
            if (-not $unverified) {
                Remove-Temp
                Fail "the file could not be checked and is not saved: $why. With --unverified it is saved unchecked"
            }
            $checked = 'not verified'
            [Console]::Error.WriteLine("wireroost: the file could not be checked: $why")
        } elseif ($file.sum -cne $actual) {
            Remove-Temp
            Fail "the file came damaged and is not saved: its SHA-256 is $actual, and the server has $($file.sum)"
        }
        if (Test-Taken $target) { Remove-Temp; Fail "$target $isTaken" }
        # Relative to the current location of PowerShell, which the methods of
        # .NET do not know.
        $full = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($target)
        # First under another name, so that whatever stops the wrapper half-way,
        # a file under the name it is to have is whole.
        $slash = [string][System.IO.Path]::DirectorySeparatorChar
        $part = ([string][System.IO.Path]::GetDirectoryName($full)).TrimEnd($slash) + $slash + '.wireroost-' + [guid]::NewGuid().ToString('N') + '.part'
        $rc = 1; $signals = @()
        try {
            $signals = @(Watch-Signals @($part, $tmpOut, $tmpIn, $tmpHdr))
            $rc = Write-New $part
            if ($rc -eq 0 -and -not (Move-New $part $full)) { $rc = 3 }
        } finally {
            Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
            foreach ($one in $signals) { $one.Dispose() }
        }
        if ($rc -ne 0) {
            Remove-Temp
            if ($rc -eq 2) { Fail "the file could not be written and is not saved: $target" }
            if (Test-Taken $target) { Fail "$target $isTaken" }
            if ($rc -eq 3 -and $script:noLink) { Fail "the file is not saved: this machine has no program link to give it its name without the risk of replacing another one, and ln -T could not do it either: $target" }
            if ($rc -eq 3 -and $slash -eq '/') { Fail "the file is not saved: it cannot get its name there without the risk of replacing another one, for which the file system has to take hard links. Name a path on another one with --output: $target" }
            Fail "cannot create the file: $target"
        }
        [System.IO.File]::WriteAllText($tmpOut, "Saved attachment $id as ${target}: $size bytes, sha256=$actual $checked.`n", $utf8)
        Write-Body -NoNewline
        if ($script:writeFailed) {
            [Console]::Error.WriteLine('wireroost: the file is saved, but the answer could not be written to the output')
            Stop-With 4
        }
    }
    'ack' {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        Test-Chat $rest[0]; $id = Get-Id 'ID' (Get-Raw 0)
        $rc = Invoke-Call 'POST' "/c/$($rest[0])/ack$(Join-Query (@("id=$id") + @(Get-Form)))" @()
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    'history' {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        $chat = $rest[0]; Test-Chat $chat
        $q = @()
        $i = 1
        while ($i -lt $rest.Count) {
            switch -CaseSensitive ($rest[$i]) {
                '--after' { $v = Get-Id '--after' (Get-Raw $i); $q += "after=$v"; $i += 2 }
                '--before' { $v = Get-Id '--before' (Get-Raw $i); $q += "before=$v"; $i += 2 }
                '--limit' { $v = Get-Int '--limit' (Get-Raw $i) '1' '50'; $q += "limit=$v"; $i += 2 }
                '--max-bytes' { $v = Get-Bytes '--max-bytes' (Get-Raw $i); $q += "max_bytes=$v"; $i += 2 }
                '--json' { $script:json = $true; $i += 1 }
                default { Remove-Temp; Fail "history: unexpected argument $($rest[$i])" }
            }
        }
        $q += @(Get-Form)
        $rc = Invoke-Call 'GET' "/c/$chat$(Join-Query $q)" @('--max-time', $longLimit)
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    'get' {
        if ($rest.Count -lt 1) { Remove-Temp; Fail 'chat name: 1-64 characters from [a-z0-9-]' }
        Test-Chat $rest[0]; $id = Get-Id 'ID' (Get-Raw 0)
        if ($rest.Count -gt 2) { Remove-Temp; Fail "get: unexpected argument $($rest[2])" }
        # The message comes the way read shows it: under its first line, indented,
        # control characters as symbols. Its text as it was sent, which can hold
        # lines that look like lines of the server, is printed only when --raw
        # asks for it.
        $form = 'format=text'
        if ($script:json) { $form = 'format=json' }
        if ($raw) {
            if ($script:json) { Remove-Temp; Fail 'get: --raw and --json do not go together' }
            $form = $null
        }
        $rc = Invoke-Call 'GET' "/c/$($rest[0])/messages/$id$(Join-Query @($form | Where-Object { $_ }))" @('--max-time', $longLimit)
        if ($rc -ne 0) { Stop-With $rc }
        if ($raw) { Show-Answer -Raw } else { Show-Answer }
    }
    'status' {
        if ($rest.Count -lt 1 -or $rest[0] -cnotin @('working', 'waiting', 'idle', 'blocked')) {
            Remove-Temp; Fail 'status: working, waiting, idle or blocked'
        }
        # Everything after the state is the text, a word --json too.
        $text = ''
        if ($rest.Count -gt 1) { $text = ($rest[1..($rest.Count - 1)] -join ' ') }
        [System.IO.File]::WriteAllText($tmpIn, $text, $utf8)
        $extra = @('-H', 'Content-Type: text/plain; charset=utf-8', '--data-binary', "@$tmpIn")
        $rc = Invoke-Call 'POST' "/status$(Join-Query (@("state=$($rest[0])") + @(Get-Form)))" $extra
        if ($rc -ne 0) { Stop-With $rc }
        Show-Answer
    }
    # doctor: what an agent's machine needs to work with the server, one check
    # after another, in the words of wireroost.sh. The token is never printed,
    # and the wrapper does not always know it: curl also takes one from a file
    # that the profile names or from .curlrc. So nothing is printed that came
    # from somebody else: of what the server answers only a number or one of a
    # few words, since it has been sent the token and may send it back, and of
    # the messages of curl, which can quote a line of the profile, only what they
    # are about, in words of this script. They go to a file for that. What is
    # left are names and paths of this machine, and these go through
    # Hide-Secrets.
    'doctor' {
        $script:failed = $false
        # Each of these prints the line of one check.
        function Write-Pass([string]$check, [string]$text) { Write-Lines @("OK   ${check}: $(Hide-Secrets $text)") }
        function Write-Fail([string]$check, [string]$text, [string]$hint) {
            $script:failed = $true
            Write-Lines @("FAIL ${check}: $(Hide-Secrets $text)", "     $(Hide-Secrets $hint)")
        }
        function Write-Skip([string]$why, [string[]]$checks) {
            foreach ($check in $checks) { Write-Lines @("SKIP ${check}: $why") }
        }
        function Stop-Doctor {
            if ($script:failed -or $script:writeFailed) { Stop-With 1 }
            Stop-With 0
        }
        # One request. Its messages are not printed: the line of the check says
        # what is wrong.
        function Invoke-Ask([string]$path, [string[]]$extra) {
            $null = Invoke-Call 'GET' $path $extra
            $script:answer = ''
            if ($script:curlCode -eq 0) { $script:answer = Get-Body }
            $script:got = "$($script:curlCode) $($script:httpCode)"
        }
        # What the error message of curl is about.
        function Get-Reason {
            $code = "curl code $($script:curlCode)"
            $said = ''
            foreach ($line in ([System.IO.File]::ReadAllText($script:curlLog, $utf8) -split "`n")) {
                if ($line -cmatch '\Acurl: \([0-9]*\) (.*)') { $said = $Matches[1] }
            }
            switch -CaseSensitive -Regex ($said) {
                'expired|EXPIRED' { return "the certificate has expired ($code)" }
                'not yet valid' { return "the certificate is not valid yet ($code)" }
                'subject name|does not match|WRONG_PRINCIPAL' { return "the certificate is for another name ($code)" }
                'REVOCATION|evocation' { return "it could not be found out whether the certificate was revoked ($code)" }
                'self-signed|self signed|UNTRUSTED| issuer ' { return "this machine does not know who issued the certificate ($code)" }
                'wrong version number|packet length|INVALID_TOKEN' { return "what answers there does not speak TLS ($code)" }
                'refused' { return "the connection is refused ($code)" }
                'imed out|timeout' { return "no connection in the allotted time ($code)" }
            }
            return $code
        }
        # Whether curl takes any certificate from the server. The option for that
        # can be in the profile, in a file that the profile names or in the
        # .curlrc of the user, under more than one name, and what curl reports
        # about the certificate (ssl_verify_result) is no proof: with Schannel on
        # Windows it is 0 also when nobody looked at it. So curl is asked to check
        # it against an empty file of certificates: it fails then, unless it does
        # not check. The file has to be there, or some versions of curl refuse the
        # call before they look at any option. With ca-native some versions have a
        # second source of certificates, so that is switched off where curl knows
        # the option. $true when nothing is checked, $false when it is, $null when
        # that is not clear.
        function Test-Unchecked {
            # Nothing of doctor writes there.
            [System.IO.File]::WriteAllText($tmpHdr, '')
            Invoke-Ask '/health' @('--cacert', $tmpHdr)
            if ($script:curlCode -eq 0) {
                $null = & $curl -q --stderr $script:curlLog --no-ca-native --version
                if ($LASTEXITCODE -eq 0) { Invoke-Ask '/health' @('--cacert', $tmpHdr, '--no-ca-native') }
            }
            if ($script:curlCode -eq 0) { return $true }
            if ($script:curlCode -in @(51, 60, 77)) { return $false }
            return $null
        }
        # The answer, or its absence, is not one of those expected.
        function Write-Odd([string]$check) {
            $what = "HTTP $($script:httpCode)"
            if ($script:curlCode -ne 0) { $what = "no answer, curl code $($script:curlCode)" }
            Write-Fail $check "the server did not answer as it should ($what)" 'Run doctor again. If it stays so, whoever runs the server finds more in its log.'
        }
        # A word of the JSON answer; '' when it is not there or has another form
        # than that field has. In a text of somebody the quotes are escaped, so it
        # does not look like a field. Of a version only the three numbers are
        # taken: too short to have a token in them. The name in you is for
        # comparing and is not printed.
        function Get-Field([string]$name) {
            if ($script:answer -cnotmatch ('(?s).*[{,]"' + $name + '":"([A-Za-z0-9.+/:-]*)"')) { return '' }
            $value = $Matches[1]
            if ($name -ceq 'disk' -and $value -cnotin @('ok', 'low', 'full')) { return '' }
            if ($name -ceq 'version') {
                if ($value.Length -gt 32 -or $value -cnotmatch '\A([0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})([-+][0-9A-Za-z.+-]+)?\z') { return '' }
                return $Matches[1]
            }
            if ($name -ceq 'you' -and ($value -cnotmatch '\A[a-z0-9-]{1,64}(/[a-z0-9-]{1,64})?\z' -or (Hide-Secrets $value) -cne $value)) { return '' }
            return $value
        }
        # The address as it is printed: without a user name, a password and
        # parameters. WIREROOST_URL can hold anything.
        $shown = 'the address in WIREROOST_URL'
        if ($base -cmatch '\Ahttps?://[\x21-\x7E]+\z') {
            $null = $base -cmatch '\A(https?://)([^/?#]*@)?([^?#]*)'
            $login = ''
            if ($Matches[2]) { $login = '[hidden]@' }
            $shown = $Matches[1] + $login + $Matches[3]
        }
        $setup = 'run the setup command that wireroost add printed for this participant again'

        if (-not $regular) {
            Write-Fail 'profile' "$cfg is not a regular file, and what is read from it is gone after one request" 'Put the profile into a file that only you can read.'
            Write-Skip 'needs a profile that can be read again' @('server', 'version', 'token', 'clock', 'wrapper')
            Stop-Doctor
        }
        $close = "chmod 600 `"$cfg`""
        if ($env:OS -eq 'Windows_NT') {
            # Two calls: the first takes away what was granted to somebody by name,
            # which /inheritance:r and /grant:r leave alone. The user by number: a
            # name can also be that of the computer.
            $user = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
            $close = "icacls `"$cfg`" /reset, then icacls `"$cfg`" /inheritance:r /grant:r `"*${user}:F`""
        }
        try { $others = Get-OtherReaders $cfgPath } catch { $others = 'its permissions could not be read' }
        if (-not $others) {
            Write-Pass 'profile' "$cfg, which only its owner can read"
        } else {
            Write-Fail 'profile' "other users of this machine may read or change $cfg, and the token is in it ($others)" "Close it: $close, and run doctor again. If somebody may have read it, ask the owner of the server for a new token."
        }

        $script:curlLog = $tmpIn
        $tls = @()
        if ($base -match '\Ahttps://') { $tls = @('tls') }
        Invoke-Ask '/health'
        $reached = $false
        $code = $script:curlCode
        if ($code -eq 0) {
            $line = ($script:answer -split "`n")[0]
            $http = $script:httpCode
            if ($http -ceq '200' -and $line -cmatch '\A\{.*"status":"ok"') {
                $reached = $true
                $disk = Get-Field 'disk'
                if ($disk) { Write-Pass 'server' "$shown works, disk $disk" } else { Write-Odd 'server' }
            } elseif ($http -ceq '503' -and $line -cmatch '\A\{.*"status":"unavailable"') {
                $reached = $true
                Write-Fail 'server' "$shown answers, but its database does not (HTTP 503)" 'Whoever runs the server finds the reason in its log.'
            } elseif ($http -ceq '200') {
                Write-Fail 'server' "what answers at $shown is not a WireRoost server" "Check the address in the profile, the port too, or $setup."
            } elseif ($http -cmatch '\A3') {
                Write-Fail 'server' "$shown sends the caller to another address (HTTP $http)" 'Put the address it leads to into the profile; often that is the same one with https://.'
            } elseif ($http -cmatch '\A5') {
                Write-Fail 'server' "what answers at $shown has no server behind it (HTTP $http)" 'Check that the server runs: wireroost health on its machine. The answer comes from a proxy in front of it.'
            } else {
                # A server from before GET /health.
                $reached = $true
                Write-Pass 'server' "$shown answers"
            }
        } elseif ($code -in @(5, 6)) {
            Write-Fail 'server' "the name in $shown is not known here, or that of a proxy" 'Check the address in the profile, or use the IP address of the server.'
        } elseif ($code -eq 28 -and $script:connected -cnotin @('', '0')) {
            Write-Fail 'server' "$shown takes the connection and does not answer" 'Check the address, the port too, and on the machine of the server: wireroost health.'
        } elseif ($code -in @(7, 28)) {
            Write-Fail 'server' "$shown is unreachable: $(Get-Reason)" 'Check the address, that the server runs (wireroost health on its machine) and that no firewall is in between.'
        } elseif ($code -in @(1, 2, 3, 4, 26)) {
            Write-Fail 'server' "curl does not take the address or a line of the profile, so nothing was sent (curl code $code)" "Look at $shown and at the lines of the profile, or $setup."
        } elseif ($code -in @(35, 51, 53, 54, 58, 59, 60, 66, 77, 80, 82, 83, 90, 91)) {
            Write-Pass 'server' "$shown takes connections"
            $hint = 'Install the root certificate of the server''s certificate authority on this machine, or name it in the profile: cacert = "/path/to/root.crt". A clock that is wrong has the same effect.'
            if ($code -eq 35) { $hint = 'Check that HTTPS is what is spoken at this address: the server itself speaks plain HTTP, and HTTPS comes from a proxy in front of it.' }
            Write-Fail 'tls' "no secure connection: $(Get-Reason)" $hint
            $tls = @()
        } else {
            Write-Fail 'server' "the connection to $shown broke (curl code $code)" 'Check the address, and what is between this machine and the server.'
        }
        if (-not $reached) {
            Write-Skip 'needs a connection to the server' ($tls + @('version', 'token', 'clock', 'wrapper'))
            Stop-Doctor
        }
        if ($tls.Count -gt 0) {
            $unchecked = Test-Unchecked
            if ($null -eq $unchecked) {
                Write-Fail 'tls' "it is not clear whether the certificate of the server is checked (curl code $($script:curlCode))" 'Run doctor again. If it stays so, look for the line insecure (or -k) in the profile and in the .curlrc of this user.'
            } elseif ($unchecked) {
                Write-Fail 'tls' 'the certificate of the server is not checked: the profile or the .curlrc of this user switches that off' 'Take the line insecure (or -k) out of it and name the root certificate in the profile: cacert = "/path/to/root.crt".'
            } else {
                Write-Pass 'tls' 'the certificate of the server is checked and accepted'
            }
        }

        Invoke-Ask '/version'
        if ($script:got -ceq '0 200') {
            $version = Get-Field 'version'
            # What the commands of this wrapper ask for, by the names that the
            # server lists.
            $missing = ''
            foreach ($need in @('agents', 'attachments', 'chats', 'help', 'history', 'inbox', 'read-new', 'send', 'status', 'text-format')) {
                if ($script:answer -cnotmatch ('"capabilities":\[[^\]]*"' + $need + '"')) { $missing += " $need" }
            }
            if ((Get-Field 'product') -cne 'WireRoost' -or -not $version) { Write-Odd 'version' }
            elseif ($missing) {
                Write-Fail 'version' "the server is $version and does not have what this wrapper asks for:$missing" "Update the server, or install the wrapper that it serves: $setup."
            } else { Write-Pass 'version' "the server is $version and has all that this wrapper asks for" }
        } elseif ($script:got -ceq '0 401') {
            Write-Skip 'the server tells its version only with a token it knows' @('version')
        } elseif ($script:got -ceq '0 404') {
            Write-Fail 'version' 'the server does not tell its version: it is older than 0.2.0' 'Update the server.'
        } else { Write-Odd 'version' }

        $began = Get-Epoch 'now'
        Invoke-Ask '/agents'
        $ended = Get-Epoch 'now'
        $now = ''; $you = ''
        if ($script:got -ceq '0 200') {
            $now = Get-Field 'now'; $you = Get-Field 'you'
            if (-not $you) { Write-Odd 'token' }
            elseif ($haveProfile -and $you -cne $profileName) {
                Write-Fail 'token' "the server takes it, but it is the token of somebody else and not of $profileName" "Two profiles were mixed up: $setup."
            } elseif ($haveProfile) { Write-Pass 'token' "the server knows it as $profileName" }
            else { Write-Pass 'token' 'the server knows it' }
        } elseif ($script:got -ceq '0 401') {
            if ($script:answer -cmatch 'missing header') {
                Write-Fail 'token' 'the profile sends none (HTTP 401)' "It has no line header = `"Authorization: Bearer ...`" in the right form: $setup."
            } else {
                Write-Fail 'token' 'the server does not know it (HTTP 401)' 'The participant was removed or has a new token: ask the owner of the server, and run the new setup command.'
            }
        } else { Write-Odd 'token' }

        # Apart by less than the request took, or by a second, is not apart: the
        # server gives whole seconds.
        $epoch = $null
        if ($now -cne 'now') { $epoch = Get-Epoch $now }
        if (-not $you) {
            Write-Skip 'needs the time of the server, which comes with an accepted token' @('clock')
        } elseif ($null -eq $epoch) {
            Write-Fail 'clock' 'the server does not say what time it has' 'Its answer has no time in it that can be read. Check what is between this machine and the server, and update the server.'
        } else {
            $apart = 0; $way = ''
            if ($epoch -gt $ended) { $apart = $epoch - $ended; $way = 'behind' }
            elseif ($epoch -lt $began) { $apart = $began - $epoch; $way = 'ahead of' }
            if ($apart -le 60) { Write-Pass 'clock' 'within a minute of the server' }
            else {
                $set = 'on Linux: timedatectl set-ntp true'
                if ($env:OS -eq 'Windows_NT') { $set = 'on Windows: w32tm /resync' }
                Write-Fail 'clock' "this machine is $apart seconds $way the server" "Set both clocks by a time server ($set). Certificates are checked against the clock too."
            }
        }

        $own = $PSCommandPath
        Invoke-Ask '/client/wireroost.ps1'
        if ($script:got -cne '0 200') { Write-Odd 'wrapper' }
        elseif (-not $own -or -not (Test-Path -LiteralPath $own -PathType Leaf)) {
            Write-Fail 'wrapper' 'this script was not started from a file, so there is nothing to compare' 'Call the installed wrapper by its path.'
        } elseif ([string]::Equals([Convert]::ToBase64String([System.IO.File]::ReadAllBytes($own)), [Convert]::ToBase64String([System.IO.File]::ReadAllBytes($tmpOut)), [StringComparison]::Ordinal)) {
            Write-Pass 'wrapper' "$own is the one the server gives"
        } else {
            Write-Fail 'wrapper' "$own is not the one the server gives" "Replace it: $curl -fsS -o `"$own`" $shown/client/wireroost.ps1, or $setup."
        }
        Stop-Doctor
    }
    default {
        Remove-Temp
        Show-Usage
        Exit-With 1
    }
}
Remove-Temp
Exit-With 0
} catch {
    # An error that nobody expected: PowerShell shows it and exits with code 1.
    $script:ended = $true
    throw
} finally {
    # Ctrl-C: PowerShell stops the script, runs only this block and would exit
    # with code 0, as if all had gone well. The code is that of wireroost.sh.
    # In a session or a program that has called the script, only the script ends.
    if (-not $script:ended) {
        foreach ($file in @($tmpOut, $tmpIn, $tmpHdr)) {
            if ($file) { try { [System.IO.File]::Delete($file) } catch { } }
        }
        if ($script:ownProcess) { [Environment]::Exit(130) }
    }
}
