//! The `parolsh` binary as scripts and tools call it.

use std::process::Command;

fn parolsh() -> Command {
    Command::new(env!("CARGO_BIN_EXE_parolsh"))
}

const JOB_SHELL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/job_shell.py");
const FAKE_AGENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_agent.py");

/// An `XDG_CONFIG_HOME` whose `parolsh/config.toml` holds `toml`. A config
/// file must exist, or the first run writes one with the agents on `PATH`.
fn config_home(toml: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("parolsh")).unwrap();
    std::fs::write(home.path().join("parolsh/config.toml"), toml).unwrap();
    home
}

#[test]
fn dash_c_returns_the_command_exit_code() {
    let status = parolsh().args(["-c", "exit 7"]).status().unwrap();

    assert_eq!(status.code(), Some(7));
}

#[test]
fn dash_c_passes_positional_arguments() {
    let output = parolsh()
        .args(["-c", "echo \"$0|$1|$2\"", "name", "-x", "second"])
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "name|-x|second\n"
    );
}

#[test]
fn dash_c_does_not_load_bashrc() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".bashrc"), "echo loaded-bashrc\n").unwrap();

    let output = parolsh()
        .args(["-c", "echo ok"])
        .env("HOME", home.path())
        .output()
        .unwrap();

    assert_eq!(String::from_utf8(output.stdout).unwrap(), "ok\n");
}

#[test]
fn version_matches_the_crate() {
    let output = parolsh().arg("--version").output().unwrap();

    let version = String::from_utf8(output.stdout).unwrap();
    let rest = version
        .strip_prefix(&format!("parolsh {}", env!("CARGO_PKG_VERSION")))
        .unwrap_or_else(|| panic!("{version}"));

    // The release's tag, or work in progress: `-dev (<commit>[, dirty])`.
    let dev = rest
        .strip_prefix("-dev (")
        .and_then(|rest| rest.strip_suffix(")\n"))
        .map(|inside| inside.strip_suffix(", dirty").unwrap_or(inside));
    assert!(
        rest == "\n" || dev.is_some_and(|commit| commit.chars().all(|c| c.is_ascii_hexdigit())),
        "{version}"
    );
}

/// Parolsh started as a job from an interactive shell must get the terminal
/// back after a `!` command, even one that takes the terminal and exits
/// without returning it. Otherwise the kernel stops Parolsh (SIGTTOU) as soon
/// as it redraws its prompt.
#[test]
fn a_bang_command_cannot_keep_the_terminal() {
    let config = config_home("");
    let steal_terminal = "!python3 -c 'import os, signal; \
        signal.signal(signal.SIGTTOU, signal.SIG_IGN); \
        os.setpgid(0, 0); os.tcsetpgrp(0, os.getpgrp())'";

    let output = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/job_shell.py"
        ))
        .arg(env!("CARGO_BIN_EXE_parolsh"))
        .arg(steal_terminal)
        .arg("!echo still-in-control")
        .arg("#exit")
        .arg("jobs; echo back-in-bash")
        .env("XDG_CONFIG_HOME", config.path())
        .env("XDG_STATE_HOME", config.path())
        .output()
        .unwrap();
    let screen = String::from_utf8(output.stdout).unwrap();

    assert!(screen.contains("\nstill-in-control\n"), "{screen}");
    assert!(screen.contains("\nback-in-bash\n"), "{screen}");
    assert!(!screen.contains("Stopped"), "{screen}");
}

/// `#agent <name>` stops the running agent and starts the other one, and
/// `#agent list` marks the active agent.
#[test]
fn agent_switches_to_another_configured_agent() {
    let config = tempfile::tempdir().unwrap();
    let dir = config.path().join("parolsh");
    std::fs::create_dir(&dir).unwrap();
    let fake_agent = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_agent.py");
    std::fs::write(
        dir.join("config.toml"),
        format!(
            r#"
            default_agent = "first"

            [agents.first]
            command = "python3"
            args = ["{fake_agent}"]
            env = {{ WHO = "agent-one" }}

            [agents.second]
            command = "python3"
            args = ["{fake_agent}"]
            env = {{ WHO = "agent-two" }}
            "#
        ),
    )
    .unwrap();

    let output = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/job_shell.py"
        ))
        .arg(env!("CARGO_BIN_EXE_parolsh"))
        .arg("env WHO")
        .arg("#agent second")
        .arg("env WHO")
        .arg("#agent list")
        .arg("#agent nope")
        .arg("#exit")
        // Plain output: the ANSI status line would redraw over the answers.
        .env("TERM", "dumb")
        .env("XDG_CONFIG_HOME", config.path())
        .env("XDG_STATE_HOME", config.path())
        .output()
        .unwrap();
    let screen = String::from_utf8(output.stdout).unwrap();

    let one = screen.find("\nagent-one").expect(&screen);
    let switched = screen
        .find("Agent changed to second. Started a new conversation.")
        .expect(&screen);
    let two = screen.find("\nagent-two").expect(&screen);
    assert!(one < switched && switched < two, "{screen}");
    assert!(screen.contains("\n* second "), "{screen}");
    assert!(
        screen.contains("no agent named `nope`. Configured: first, second"),
        "{screen}"
    );
}

/// A pasted text with line breaks is one input: nothing runs until Enter,
/// then every line runs once. Without bracketed paste, each line break was
/// an Enter and the rest of the paste was lost.
#[test]
fn a_multi_line_paste_is_one_input() {
    let config = config_home("");

    let output = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/job_shell.py"
        ))
        .arg(env!("CARGO_BIN_EXE_parolsh"))
        .arg(r"paste:!echo pasted-one\necho pasted-two")
        .arg("")
        .arg("#exit")
        .env("TERM", "xterm-256color")
        .env("XDG_CONFIG_HOME", config.path())
        .env("XDG_STATE_HOME", config.path())
        .output()
        .unwrap();
    let screen = String::from_utf8(output.stdout).unwrap();

    assert!(screen.contains("\npasted-one\n"), "{screen}");
    assert!(screen.contains("\npasted-two\n"), "{screen}");
}

/// The first run writes the configuration with the agents found on PATH,
/// starts the default one, and says so; the next run leaves the file alone.
#[test]
fn the_first_run_configures_the_agents_on_path() {
    let config = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    // A `claude-agent-acp` that is really the fake agent, first on PATH.
    let fake = bin.path().join("claude-agent-acp");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\nexec python3 {FAKE_AGENT} \"$@\"\n"),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&fake).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&fake, permissions).unwrap();
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let run = || {
        let output = Command::new("python3")
            .arg(JOB_SHELL)
            .arg(env!("CARGO_BIN_EXE_parolsh"))
            .arg("env PWD")
            .arg("#exit")
            .env("TERM", "dumb")
            .env("PATH", &path)
            .env("XDG_CONFIG_HOME", config.path())
            .env("XDG_STATE_HOME", config.path())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };

    let screen = run();

    let file = config.path().join("parolsh/config.toml");
    assert!(
        screen.contains(&format!("Created {}", file.display())),
        "{screen}"
    );
    assert!(
        screen.contains("Using claude; switch with #agent <name>."),
        "{screen}"
    );
    // The fake agent answered: the configured agent was started.
    assert!(!screen.contains("no agent configured"), "{screen}");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("\n[agents.claude]\ncommand = \"claude-agent-acp\"\n"));
    assert!(written.contains("\ndefault_agent = \"claude\"\n"));

    let screen = run();

    assert!(!screen.contains("Created "), "{screen}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), written);
}

/// `#config` lists the configuration files; `#config sample` prints the
/// built-in sample.
#[test]
fn config_shows_the_files_and_the_sample() {
    let config = config_home("");
    let output = Command::new("python3")
        .arg(JOB_SHELL)
        .arg(env!("CARGO_BIN_EXE_parolsh"))
        .arg("#config")
        .arg("#config sample")
        .arg("#exit")
        .env("TERM", "dumb")
        .env("XDG_CONFIG_HOME", config.path())
        .env("XDG_STATE_HOME", config.path())
        .output()
        .unwrap();
    let screen = String::from_utf8(output.stdout).unwrap();

    let global = config.path().join("parolsh/config.toml");
    assert!(
        screen.contains(&format!("Global:  {}\n", global.display())),
        "{screen}"
    );
    assert!(
        screen.contains("Project: none (#project init creates one here)"),
        "{screen}"
    );
    assert!(
        screen.contains("# Parolsh configuration: every option, commented out."),
        "{screen}"
    );
}

/// Runs Parolsh with the fake agent as the only agent, `extra` added to the
/// configuration, and returns the screen after typing `lines`.
fn with_fake_agent(extra: &str, lines: &[&str]) -> String {
    with_fake_agent_on(extra, lines, "dumb")
}

fn with_fake_agent_on(extra: &str, lines: &[&str], term: &str) -> String {
    with_fake_agent_flags(extra, "", lines, term)
}

/// Like `with_fake_agent_on`, with `flags` on Parolsh's command line.
fn with_fake_agent_flags(extra: &str, flags: &str, lines: &[&str], term: &str) -> String {
    let config = format!(
        "{extra}\ndefault_agent = \"fake\"\n[agents.fake]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\n"
    );
    screen(&config, flags, lines, term)
}

/// Runs Parolsh with `config` and `flags`, and returns the screen after
/// typing `lines`.
fn screen(config: &str, flags: &str, lines: &[&str], term: &str) -> String {
    terminal_output(config, flags, lines, term, false)
}

/// What Parolsh wrote to the terminal, escape sequences included.
fn raw_output(lines: &[&str]) -> String {
    let config = format!(
        "default_agent = \"fake\"\n[agents.fake]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\n"
    );
    terminal_output(&config, "", lines, "xterm-256color", true)
}

fn terminal_output(config: &str, flags: &str, lines: &[&str], term: &str, raw: bool) -> String {
    let home = config_home(config);
    run_in(home.path(), flags, lines, term, raw)
}

/// Runs Parolsh with the configuration and state in `home`, which stays:
/// a second run sees what the first saved.
fn run_in(home: &std::path::Path, flags: &str, lines: &[&str], term: &str, raw: bool) -> String {
    let mut command = Command::new("python3");
    command
        .arg(JOB_SHELL)
        .arg(format!("{} {flags}", env!("CARGO_BIN_EXE_parolsh")))
        .args(lines)
        .arg("#exit")
        .env("TERM", term)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_STATE_HOME", home);
    if raw {
        command.env("JOB_SHELL_RAW", "1");
    }
    String::from_utf8(command.output().unwrap().stdout).unwrap()
}

/// `#options` lists the agent's options with the current value marked, and
/// `#options <id> <value>` sets one, checked against the offered values.
#[test]
fn options_are_listed_and_set_during_the_run() {
    let screen = with_fake_agent(
        "",
        &[
            "#options",
            "#options effort low",
            "opts",
            "#options effort max",
        ],
    );

    assert!(
        screen.contains("  effort             low, high*\n"),
        "{screen}"
    );
    assert!(
        screen.contains("  fast               true, false*\n"),
        "{screen}"
    );
    assert!(
        screen.contains("effort = low, until you leave Parolsh."),
        "{screen}"
    );
    assert!(screen.contains(r#""effort": "low""#), "{screen}");
    assert!(
        screen.contains("`effort` has no value `max`. Values: low, high"),
        "{screen}"
    );
}

/// `thinking = "show"` prints the reasoning before the answer; `"hidden"`
/// keeps it out.
#[test]
fn thinking_can_be_shown_or_hidden() {
    let shown = with_fake_agent("thinking = \"show\"", &["think"]);
    let hidden = with_fake_agent("thinking = \"hidden\"", &["think"]);

    assert!(
        shown.contains("Let me think.\nAlmost there\ndone"),
        "{shown}"
    );
    assert!(!hidden.contains("Let me think."), "{hidden}");
    assert!(hidden.contains("\ndone"), "{hidden}");
}

/// On an ANSI terminal the answer's markdown is rendered while it streams:
/// markers are hidden even when a chunk cuts them in half. `markdown = false`
/// keeps the raw text.
#[test]
fn markdown_is_rendered_on_ansi_terminals() {
    let rendered = with_fake_agent_on("", &["md"], "xterm-256color");
    let raw = with_fake_agent_on("markdown = false", &["md"], "xterm-256color");

    // The status line is redrawn in place; this log keeps its text in front
    // of each line, so only the ends of the lines are compared.
    assert!(rendered.contains("• bold and code\n"), "{rendered}");
    assert!(rendered.contains("Title\n"), "{rendered}");
    assert!(
        !rendered.contains("**") && !rendered.contains("## "),
        "{rendered}"
    );
    assert!(raw.contains("- **bold** and `code`\n"), "{raw}");
    assert!(raw.contains("## Title\n"), "{raw}");
}

/// Plain text goes where `input`, or `--input` over it, says. `echo $((6*7))`
/// prints 42 only when the shell runs it.
#[test]
fn input_sets_where_plain_text_goes_at_start() {
    let line = "echo $((6*7))";
    let ran = |screen: String| screen.contains("\n42\n");

    assert!(!ran(with_fake_agent("", &[line])));
    assert!(ran(with_fake_agent("input = \"shell\"", &[line])));
    assert!(ran(with_fake_agent_flags(
        "",
        "--input=shell",
        &[line],
        "dumb"
    )));
    assert!(!ran(with_fake_agent_flags(
        "input = \"shell\"",
        "--input=agent",
        &[line],
        "dumb"
    )));
}

/// A `cd` in a shell command moves where the next ones run, not the
/// agent; `#cd .` brings the agent there.
#[test]
fn a_cd_moves_the_shell_and_hash_cd_brings_the_agent() {
    let screen = with_fake_agent("", &["!cd / && exit 3", "!pwd", "where", "#cd .", "here"]);

    let start = env!("CARGO_MANIFEST_DIR");
    assert!(screen.contains("exit 3\n"), "{screen}");
    assert!(screen.contains("\n/\n"), "{screen}");
    assert!(screen.contains(&format!("|{start}] where")), "{screen}");
    assert!(screen.contains("|/] here"), "{screen}");
}

/// Without an agent configured, plain text can only go to the shell.
#[test]
fn without_an_agent_plain_text_goes_to_the_shell() {
    let screen = screen("", "", &["echo $((6*7))"], "dumb");

    assert!(screen.contains("\n42\n"), "{screen}");
}

/// `!+command` runs the command, shows its output, and sends it with the
/// next message only.
#[test]
fn bang_plus_shares_the_output_with_the_next_message() {
    let screen = with_fake_agent(
        "",
        &["!+echo shared-marker; (exit 4)", "blocks", "blocks", "!+"],
    );

    assert!(screen.contains("\nshared-marker\n"), "{screen}");
    assert!(
        screen.contains("(output of `echo shared-marker; (exit 4)` goes with your next message)"),
        "{screen}"
    );
    // The first message carries the output, with the command and exit code.
    assert!(
        screen.contains("The user ran the shell command `echo shared-marker; (exit 4)`"),
        "{screen}"
    );
    assert!(screen.contains("(exit code 4)"), "{screen}");
    // Only the command's output, not what the shell printed while starting.
    assert!(
        screen.contains("Its output:\\n```\\nshared-marker\\n```"),
        "{screen}"
    );
    // The next one does not.
    assert!(screen.contains("\n[]\n"), "{screen}");
    assert!(screen.contains("usage: !+<command>"), "{screen}");
}

/// An agent reachable only through the PATH that ~/.profile sets up, as
/// with npm agents under nvm. `always`, and `auto` when not started from a
/// shell, import that PATH and the agent starts; `never`, and `auto` from a
/// shell, give a clear error instead of an internal one.
#[test]
fn the_shell_environment_makes_profile_agents_reachable() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("nvm-bin");
    std::fs::create_dir(&bin).unwrap();
    let agent = bin.join("fake-acp");
    std::fs::write(
        &agent,
        format!("#!/bin/sh\nexec python3 {FAKE_AGENT} \"$@\"\n"),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&agent).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&agent, permissions).unwrap();
    std::fs::write(
        home.path().join(".profile"),
        format!("export PATH=\"{}:$PATH\"\n", bin.display()),
    )
    .unwrap();
    // `launcher`: started directly, not from a shell.
    let run = |shell_env: &str, launcher: bool| {
        let config = config_home(&format!(
            "shell_env = \"{shell_env}\"\ndefault_agent = \"fake\"\n[agents.fake]\ncommand = \"fake-acp\"\n"
        ));
        let parolsh = env!("CARGO_BIN_EXE_parolsh");
        let start = if launcher {
            format!("exec:{parolsh}")
        } else {
            parolsh.to_string()
        };
        let output = Command::new("python3")
            .arg(JOB_SHELL)
            .arg(start)
            .arg("env PAROLSH_MARK")
            .arg("#exit")
            .env("TERM", "dumb")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", config.path())
            .env("XDG_STATE_HOME", config.path())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };

    let imported = run("always", false);
    let not_imported = run("never", false);
    let auto_from_launcher = run("auto", true);
    let auto_from_shell = run("auto", false);

    // The agent started and answered (the variable is not set: "<unset>").
    assert!(imported.contains("\n<unset>\n"), "{imported}");
    assert!(
        auto_from_launcher.contains("\n<unset>\n"),
        "{auto_from_launcher}"
    );
    // Started from a shell, `auto` trusts the environment it was given.
    assert!(
        auto_from_shell.contains("cannot start `fake-acp`: not found on PATH."),
        "{auto_from_shell}"
    );
    assert!(
        not_imported.contains("cannot start `fake-acp`: not found on PATH."),
        "{not_imported}"
    );
    assert!(!not_imported.contains("Internal error"), "{not_imported}");
}

/// An agent that ignores the cancel: after 5 s Parolsh stops waiting and the
/// prompt is back. The next message waits for that turn, then runs.
#[test]
fn a_cancel_the_agent_ignores_ends_the_turn_after_a_while() {
    let screen = with_fake_agent("", &["stuck", "key:\\x03", "wait:5", "hello"]);

    assert!(
        screen.contains("(cancelled — the agent did not confirm)"),
        "{screen}"
    );
    // The fake agent answers "[<session>|<mode>|<cwd>] <text>".
    assert!(screen.contains("] hello\n"), "{screen}");
}

/// A second Ctrl+C stops waiting at once.
#[test]
fn a_second_ctrl_c_stops_waiting_for_the_cancel() {
    let screen = with_fake_agent("", &["stuck", "key:\\x03", "key:\\x03"]);

    assert!(
        screen.contains("(cancelled — the agent did not confirm)"),
        "{screen}"
    );
}

/// Ctrl+C is seen even when the agent never pauses between events.
#[test]
fn ctrl_c_cancels_an_agent_that_streams_nonstop() {
    let screen = with_fake_agent("", &["stream", "key:\\x03"]);

    assert!(screen.contains("(cancelled)"), "{screen}");
    assert!(!screen.contains("did not confirm"), "{screen}");
}

/// `#audit` lists what ran, what was shared and sent, what the agent did and
/// what was answered, in order.
#[test]
fn audit_shows_what_happened_in_this_run() {
    let screen = with_fake_agent(
        "",
        &[
            "!echo local",
            "!+echo shared",
            "perm",
            "1",
            "tools",
            "#audit",
        ],
    );
    let audit = &screen[screen.rfind("#audit").unwrap()..];
    let expected = [
        "USER     !echo local · exit 0",
        "USER     !+echo shared · exit 0 · 7 B kept",
        "SHARED   1 output(s), 7 B → fake",
        "USER     → fake: perm",
        "AGENT    asks: Writing to notes.txt",
        "USER     → Allow once",
        "PAROLSH  turn ended · ",
        "USER     → fake: tools",
        "AGENT    read: Read a.rs [/tmp/a] · completed",
        "AGENT    Read b · failed",
    ];

    let mut rest = audit;
    for line in expected {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("missing or out of order: {line}\n{audit}"));
        rest = &rest[at + line.len()..];
    }
}

/// What the agent does after its turn ended (a background task woke it up)
/// is printed above the prompt, and its tool calls are in `#audit`.
#[test]
fn the_agent_is_heard_between_turns() {
    let screen = with_fake_agent("", &["later", "wait:2", "#audit"]);

    let between = &screen[screen.find("(the agent, between turns)").expect(&screen)..];
    for line in ["• Read log", "background done", "all good"] {
        assert!(between.contains(line), "missing {line}\n{screen}");
    }
    let audit = &screen[screen.rfind("#audit").unwrap()..];
    assert!(audit.contains("AGENT    Read log"), "{audit}");
}

/// A tool call the agent started between turns, still running when the next
/// message is sent, is recorded as finished when it ends in that turn.
#[test]
fn a_tool_call_started_between_turns_finishes_in_the_next_turn() {
    let screen = with_fake_agent("", &["later busy", "wait:2", "hello", "#audit"]);

    let audit = &screen[screen.rfind("#audit").unwrap()..];
    assert!(audit.contains("AGENT    Run tests · completed"), "{audit}");
}

/// A tool call the agent runs between turns is on the right of the prompt,
/// with its time; a message sent meanwhile starts its turn showing it.
#[test]
fn a_tool_call_running_between_turns_is_shown() {
    let output = raw_output(&["later busy", "wait:2", "hello"]);

    assert!(output.contains("⚙ Run tests · 0:0"), "{output:?}");
    assert!(output.contains("Running: Run tests ("), "{output:?}");
}

/// A tool call may come completed or failed from the start, with no update
/// after it: that is how it ended.
#[test]
fn a_tool_call_sent_already_finished_is_recorded_as_finished() {
    let screen = with_fake_agent("", &["done", "later done", "wait:2", "#audit"]);

    let audit = &screen[screen.rfind("#audit").unwrap()..];
    for line in [
        "AGENT    Edit a · completed",
        "AGENT    Edit b · failed",
        "AGENT    Already done · completed",
    ] {
        assert_eq!(audit.matches(line).count(), 1, "{line}\n{audit}");
    }
}

/// A tool call its turn left without an end, as when it is cancelled, is not
/// shown as running any more; one that runs since before the turn still is.
#[test]
fn a_tool_call_ends_with_its_turn() {
    let output = raw_output(&["hang", "wait:1", "key:\\x03", "wait:2"]);
    assert!(output.contains("Running: Hung ("), "{output:?}");
    assert!(!output.contains("⚙ Hung"), "{output:?}");

    let output = raw_output(&[
        "later stay",
        "wait:2",
        "hang",
        "wait:1",
        "key:\\x03",
        "wait:2",
    ]);
    let after = &output[output.rfind("(cancelled)").expect(&output)..];
    assert!(after.contains("⚙ Stays · 0:0"), "{output:?}");
}

/// While the prompt is back, an earlier call can finish before the abandoned
/// turn acknowledges cancellation.
#[test]
fn a_call_finishes_at_the_prompt_during_an_abandoned_turn() {
    let output = raw_output(&[
        "later stay",
        "stuck finish",
        "key:\\x03",
        "key:\\x03",
        "wait:2",
        "#audit",
    ]);
    let (before, after) = output
        .split_once("(cancelled — the agent did not confirm)")
        .expect(&output);
    assert!(before.contains("⚙ Stays"), "{before:?}");
    assert!(after.contains("Stays · completed"), "{after:?}");
    assert!(!after.contains("⚙ Stays"), "{after:?}");
}

/// Sending the next message cancels the abandoned turn again. Only the
/// earlier call's final status should get through while we wait.
#[test]
fn a_call_fails_while_the_next_turn_waits_for_an_abandoned_turn() {
    let output = raw_output(&[
        "later stay",
        "stuck fail",
        "key:\\x03",
        "key:\\x03",
        "done",
        "#audit",
    ]);
    assert!(!output.contains("Abandoned work"), "{output:?}");
    assert!(!output.contains("Ignored rename"), "{output:?}");
    let (_, after) = output
        .split_once("(cancelled — the agent did not confirm)")
        .expect(&output);
    assert!(after.contains("Stays · failed"), "{after:?}");
    assert!(!after.contains("⚙ Stays"), "{after:?}");
}

/// A permission request between turns takes the prompt, is answered, and
/// the prompt comes back.
#[test]
fn the_agent_can_ask_between_turns() {
    let screen = with_fake_agent("", &["later perm", "wait:1", "1", "wait:1", "#audit"]);

    assert!(
        screen.contains("Permission requested: Writing to notes.txt"),
        "{screen}"
    );
    assert!(screen.contains("chose:allow-once"), "{screen}");
    let audit = &screen[screen.rfind("#audit").unwrap()..];
    assert!(audit.contains("USER     → Allow once"), "{audit}");
}

/// The terminal's title names the conversation (the directory before the
/// agent titles it) and, while background tasks run, spins and counts them.
/// The prompt shows them on the right with their time. The previous title is
/// put back on exit.
#[test]
fn background_tasks_show_in_the_title_and_the_prompt() {
    let output = raw_output(&["bg", "wait:4"]);
    let titles: Vec<&str> = output
        .split("\x1b]2;")
        .skip(1)
        .filter_map(|rest| rest.split_once('\x07').map(|(title, _)| title))
        .collect();

    let saved = output.find("\x1b[22;0t").expect("title not saved");
    assert!(saved < output.find("\x1b]2;").unwrap(), "{output:?}");
    // The directory comes first; the end of a path is the same everywhere.
    assert!(
        titles[0].starts_with("parolsh · ") && titles[0].contains('/'),
        "{titles:?}"
    );
    let running = titles
        .iter()
        .position(|title| title.ends_with(" 1 bg · parolsh · Fake background work"))
        .expect("no title with the running task");
    // Then the task ends: no spinner, no count.
    assert_eq!(
        titles.last(),
        Some(&"parolsh · Fake background work"),
        "{titles:?}"
    );
    assert!(running < titles.len() - 1);
    assert!(output.contains("⧗ 1 bg · 0:0"), "{output:?}");
    let restored = output.rfind("\x1b[23;0t").expect("title not restored");
    assert!(restored > output.rfind("\x1b]2;").unwrap());
}

/// A resumed session shows the title saved with it, before the agent gives
/// it again: the fake agent does not, on resume.
#[test]
fn a_resumed_session_shows_its_title_in_the_terminal() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["bg", "wait:4"], "dumb", false);

    let output = run_in(home.path(), "--resume 1", &[], "xterm-256color", true);
    let titles: Vec<&str> = output
        .split("\x1b]2;")
        .skip(1)
        .filter_map(|rest| rest.split_once('\x07').map(|(title, _)| title))
        .collect();

    assert!(output.contains("Resumed session 1"), "{output:?}");
    assert_eq!(
        titles.last(),
        Some(&"parolsh · Fake background work"),
        "{titles:?}"
    );
}

/// `@path` words that name a file go with the message as resource links
/// (absolute `file://` URIs), before the text; other `@words` stay text.
#[test]
fn mentioned_files_go_with_the_message_as_links() {
    let screen = with_fake_agent("", &["blocks @Cargo.toml and @nothing", "#audit"]);
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

    assert!(
        screen.contains(&format!(r#"["Cargo.toml file://{manifest}"]"#)),
        "{screen}"
    );
    let audit = &screen[screen.rfind("#audit").unwrap()..];
    assert!(
        audit.contains("→ fake: blocks @Cargo.toml and @nothing · 1 file linked"),
        "{audit}"
    );
}

fn fake_agent_home(extra: &str) -> tempfile::TempDir {
    config_home(&format!(
        "{extra}\ndefault_agent = \"fake\"\n[agents.fake]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\n"
    ))
}

/// The lines `#audit 1` printed, without the times.
fn audit_of(screen: &str) -> Vec<String> {
    let from = screen.rfind("#audit 1").expect("no #audit 1");
    screen[from..]
        .lines()
        .skip(1)
        .take_while(|line| line.len() > 9 && line.as_bytes()[7] == b' ')
        .map(|line| line[9..].to_string())
        .collect()
}

/// What a run did is still there in the next one: `#sessions` lists it and
/// `#audit 1` shows it, with the agent's answers and your `!command` lines
/// (never their output); `#forget` removes the session.
#[test]
fn the_history_keeps_sessions_across_runs() {
    let home = fake_agent_home("");
    run_in(
        home.path(),
        "",
        &["!echo local", "!+echo shared", "perm", "1", "tools"],
        "dumb",
        false,
    );

    let screen = run_in(home.path(), "", &["#sessions", "#audit 1"], "dumb", false);
    let sessions = &screen[screen.find("#sessions").unwrap()..];
    // Number, date, agent, entries, and the first message as its title.
    assert!(
        sessions
            .lines()
            .any(|line| line.trim_start().starts_with("1  ")
                && line.contains(" fake ")
                && line.ends_with("  perm")),
        "{sessions}"
    );
    let audit = audit_of(&screen);
    let expected = [
        "USER     !echo local · exit 0",
        "USER     !+echo shared · exit 0 · 7 B kept",
        "SHARED   1 output(s), 7 B → fake",
        "USER     → fake: perm",
        "AGENT    asks: Writing to notes.txt",
        "USER     → Allow once",
        "AGENT    answer: chose:allow-once",
        "USER     → fake: tools",
        "AGENT    read: Read a.rs [/tmp/a] · completed",
        "AGENT    Read b · failed",
        "AGENT    answer: done",
    ];
    for line in expected {
        assert!(
            audit.iter().any(|saved| saved == line),
            "missing {line}: {audit:#?}"
        );
    }
    // The command's line is kept, not what it printed.
    assert!(!audit.iter().any(|line| line == "local"), "{audit:#?}");

    // It asks first, saying which session: anything but `y` keeps it.
    let screen = run_in(
        home.path(),
        "",
        &["#forget 1", "", "#audit 1"],
        "dumb",
        false,
    );
    assert!(screen.contains("Session 1: \"perm\", "), "{screen}");
    assert!(
        screen.contains("Remove it from the history? [y/N]"),
        "{screen}"
    );
    assert!(screen.contains("Session 1 is kept."), "{screen}");
    assert!(screen.contains("USER     → fake: perm"), "{screen}");

    let screen = run_in(
        home.path(),
        "",
        &["#forget 1", "y", "#audit 1"],
        "dumb",
        false,
    );
    assert!(
        screen.contains("Session 1 removed from the history."),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: no session 1, see #sessions all"),
        "{screen}"
    );
}

/// A search of the history as the agent's tools do it: `parolsh mcp`, with
/// `flags` after the project.
fn agent_search(home: &std::path::Path, flags: &[&str], query: &str) -> String {
    use std::io::Write;
    let mut server = parolsh()
        .args(["mcp", "--db"])
        .arg(home.join("parolsh/history.db"))
        .args(["--project", env!("CARGO_MANIFEST_DIR")])
        .args(flags)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let request = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"search_history","arguments":{{"query":"{query}"}}}}}}"#
    );
    writeln!(server.stdin.take().unwrap(), "{request}").unwrap();
    let output = server.wait_with_output().unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

/// By default your `!commands`, typed with `!` or in shell mode, are saved for
/// you: `#redraw` shows them again in the next run. The agent's tools do not
/// return them, and it does not get the flag that would.
#[test]
fn commands_are_saved_for_you_and_not_for_the_agent() {
    let home = fake_agent_home("");
    let lines = [
        "!echo with-bang",
        "!",
        "echo in-lock-mode",
        "?hello",
        "?mcp",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        !screen.contains("the agent can read your !commands"),
        "{screen}"
    );
    // The MCP server the agent got: without `--commands`.
    assert!(screen.contains(r#""--project", ""#), "{screen}");
    assert!(!screen.contains("--commands"), "{screen}");

    let screen = run_in(home.path(), "--continue", &["#redraw"], "dumb", false);
    let shown = &screen[screen.rfind("#redraw").unwrap()..];
    for line in ["!echo with-bang · exit 0", "!echo in-lock-mode · exit 0"] {
        assert!(shown.contains(line), "missing {line}\n{shown}");
    }

    assert_eq!(agent_search(home.path(), &[], "echo"), "No matches.");
    assert!(agent_search(home.path(), &[], "hello").contains("[hello]"));
    let shared = agent_search(home.path(), &["--commands"], "echo");
    assert!(shared.contains("[echo] with-bang"), "{shared}");
}

/// `commands = "shared"` gives them to the agent too, and the banner says
/// so; `save_commands = true`, from before, means the same. With `"off"`
/// they are not saved.
#[test]
fn commands_can_be_shared_with_the_agent_or_not_saved() {
    for setting in ["commands = \"shared\"", "save_commands = true"] {
        let home = fake_agent_home(setting);
        let screen = run_in(home.path(), "", &["!echo local", "mcp"], "dumb", false);
        assert!(
            screen.contains("the agent can read your !commands in the history"),
            "{setting}: {screen}"
        );
        assert!(screen.contains(r#""--commands", "#), "{setting}: {screen}");
    }

    let home = fake_agent_home("commands = \"off\"");
    run_in(home.path(), "", &["!echo local", "hello"], "dumb", false);
    let screen = run_in(home.path(), "", &["#audit 1"], "dumb", false);
    let audit = audit_of(&screen);
    assert!(
        audit.iter().any(|line| line == "USER     → fake: hello"),
        "{audit:#?}"
    );
    assert!(
        !audit.iter().any(|line| line.contains("echo local")),
        "{audit:#?}"
    );
}

/// The input history holds every line typed, `!commands` too: it is readable
/// by the user only, even one made by an earlier version.
#[test]
fn the_input_history_is_readable_by_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let home = fake_agent_home("");
    let history = home.path().join("parolsh/history");
    std::fs::write(&history, "!old line\n").unwrap();
    std::fs::set_permissions(&history, std::fs::Permissions::from_mode(0o664)).unwrap();

    run_in(home.path(), "", &["!echo typed"], "dumb", false);

    let mode = std::fs::metadata(&history).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let lines = std::fs::read_to_string(&history).unwrap();
    assert!(
        lines.contains("!old line") && lines.contains("!echo typed"),
        "{lines}"
    );
}

/// `#new private` saves nothing of that conversation; the next `#new` saves
/// again.
#[test]
fn a_private_conversation_is_not_saved() {
    let home = fake_agent_home("");
    let screen = run_in(
        home.path(),
        "",
        &["#new private", "secret plan", "#new", "public plan"],
        "dumb",
        false,
    );
    assert!(
        screen.contains("Started a private conversation: it is not saved in the history."),
        "{screen}"
    );

    let screen = run_in(home.path(), "", &["#sessions"], "dumb", false);
    let sessions = &screen[screen.rfind("#sessions").unwrap()..];
    assert!(sessions.contains("public plan"), "{sessions}");
    assert!(!sessions.contains("secret"), "{sessions}");
}

/// A home whose fake agent gets `args` after the script.
fn fake_agent_home_with(args: &[&str]) -> tempfile::TempDir {
    let args: Vec<String> = std::iter::once(FAKE_AGENT)
        .chain(args.iter().copied())
        .map(|arg| format!("\"{arg}\""))
        .collect();
    config_home(&format!(
        "default_agent = \"fake\"\n[agents.fake]\ncommand = \"python3\"\nargs = [{}]\n",
        args.join(", ")
    ))
}

/// Rewrites the agent's arguments in `home`, keeping the history.
fn set_agent_args(home: &std::path::Path, args: &[&str]) {
    let fresh = fake_agent_home_with(args);
    std::fs::copy(
        fresh.path().join("parolsh/config.toml"),
        home.join("parolsh/config.toml"),
    )
    .unwrap();
}

/// `#resume <n>` goes back to the agent's conversation of session `n` (the
/// fake agent answers with its session id), and what follows is saved in
/// that session.
#[test]
fn resume_goes_back_to_the_agents_conversation() {
    let home = fake_agent_home_with(&[]);
    let first = run_in(home.path(), "", &["hello"], "dumb", false);
    assert!(first.contains("[s1|default|"), "{first}");

    // The next run's own conversation is s10: only a resume brings s1 back.
    set_agent_args(home.path(), &["--sessions-from", "10"]);
    let screen = run_in(home.path(), "", &["#resume 1", "who"], "dumb", false);
    assert!(
        screen.contains("Resumed session 1: the agent remembers that conversation."),
        "{screen}"
    );
    assert!(screen.contains("[s1|default|"), "{screen}");
    assert!(!screen.contains("[s10|"), "{screen}");

    let screen = run_in(home.path(), "", &["#audit 1"], "dumb", false);
    let audit = audit_of(&screen);
    for line in ["USER     → fake: hello", "USER     → fake: who"] {
        assert!(
            audit.iter().any(|saved| saved == line),
            "missing {line}: {audit:#?}"
        );
    }
}

/// `#audit` after `#resume` shows the session from the history: what was
/// said in the earlier run too, not only this run's.
#[test]
fn audit_after_resume_shows_the_whole_session() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["hello"], "dumb", false);

    let screen = run_in(
        home.path(),
        "",
        &["#resume 1", "who", "#audit"],
        "dumb",
        false,
    );
    let audit = &screen[screen.rfind("#audit").unwrap()..];
    let mut rest = audit;
    for line in ["USER     → fake: hello", "USER     → fake: who"] {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("missing or out of order: {line}\n{audit}"));
        rest = &rest[at + line.len()..];
    }
}

/// An agent that only loads a conversation replays it: the replay is not
/// shown again. One that cannot resume says so.
#[test]
fn a_loaded_conversation_is_not_replayed_and_some_agents_cannot_resume() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["hello"], "dumb", false);

    set_agent_args(home.path(), &["--load-only", "--sessions-from", "10"]);
    let screen = run_in(home.path(), "", &["#resume 1", "who"], "dumb", false);
    assert!(screen.contains("Resumed session 1"), "{screen}");
    assert!(screen.contains("[s1|default|"), "{screen}");
    assert!(!screen.contains("replayed old answer"), "{screen}");

    set_agent_args(home.path(), &["--no-resume"]);
    let screen = run_in(home.path(), "", &["#resume 1"], "dumb", false);
    assert!(
        screen.contains("cannot resume session 1: this agent cannot resume a conversation"),
        "{screen}"
    );
}

/// The agent gets the history as an MCP server, `parolsh mcp` for this
/// project, except in a private conversation, which only gets the spells.
#[test]
fn the_agent_gets_the_history_as_an_mcp_server() {
    let home = fake_agent_home_with(&[]);
    let screen = run_in(
        home.path(),
        "",
        &["mcp", "#new private", "mcp"],
        "dumb",
        false,
    );
    let db = home.path().join("parolsh/history.db");
    // With the conversation's token, under which `#share` gives it sessions.
    let expected = format!(
        r#"[{{"name": "parolsh-history", "args": ["mcp", "--db", "{}", "--project", "{}", "--shares", ""#,
        db.display(),
        env!("CARGO_MANIFEST_DIR")
    );

    assert!(screen.contains(&expected), "{screen}");
    let private = &screen[screen.find("Started a private conversation").unwrap()..];
    assert!(
        private.contains(r#"[{"name": "parolsh-spells""#),
        "{private}"
    );
    assert!(!private.contains("parolsh-history"), "{private}");
}

/// The agent also gets the spells as an MCP server, `parolsh mcp
/// --spells`, in private conversations too. `#cast` lists them,
/// and `#cast <name> [args]` asks the agent to cast one.
#[test]
fn the_agent_gets_the_spells_as_an_mcp_server_and_cast_asks_it() {
    let home = fake_agent_home_with(&[]);
    let spell = home.path().join("parolsh/spells/vs-install-mod");
    std::fs::create_dir_all(&spell).unwrap();
    std::fs::write(
        spell.join("spell.toml"),
        "description = \"Install a mod\"\ninstructions = \"Copy it.\"\n\
         args = [{ name = \"file\" }]\n",
    )
    .unwrap();

    let screen = run_in(
        home.path(),
        "",
        &[
            "#new private",
            "mcp",
            "#cast",
            "#cast vs-install-mod ./my mod.zip",
            "#cast nope",
        ],
        "dumb",
        false,
    );

    let here = home.path().join("parolsh/run");
    let expected = format!(
        r#"[{{"name": "parolsh-spells", "args": ["mcp", "--spells", "--here", "{}/"#,
        here.display()
    );
    assert!(screen.contains(&expected), "{screen}");
    assert!(
        screen.contains("  vs-install-mod <file>  Install a mod\n"),
        "{screen}"
    );
    assert!(
        screen.contains("Cast the spell `vs-install-mod` with: ./my mod.zip"),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: no spell `nope`, see #cast"),
        "{screen}"
    );
    // What Parolsh shares with the spells' server goes with it.
    assert_eq!(std::fs::read_dir(&here).unwrap().count(), 0);
}

/// A spell in the background is in `#jobs`, and leaving or a new
/// conversation stops it after a warning, with all it started. One that ended is said at the
/// prompt, once.
#[test]
fn spells_in_the_background_are_listed_said_and_stopped_with_the_conversation() {
    let home = fake_agent_home_with(&[]);
    // As the spells' server writes them: one running, in its own process
    // group, and one that ended.
    std::fs::write(
        home.path().join("spawn.sh"),
        r#"jobs=$(echo "$XDG_STATE_HOME"/parolsh/run/*/jobs)
pid=$(python3 -c 'import subprocess; d = subprocess.DEVNULL; print(subprocess.Popen(["sleep", "60"], start_new_session=True, stdin=d, stdout=d, stderr=d).pid)')
echo "$pid" > "$XDG_STATE_HOME/pid"
printf '{"id":1,"spell":"hang","args":["a"],"pgid":%s,"started":0,"exit":null}' "$pid" > "$jobs/1.json"
printf '{"id":2,"spell":"quick","args":[],"pgid":1,"started":0,"exit":3}' > "$jobs/2.json"
"#,
    )
    .unwrap();

    let screen = run_in(
        home.path(),
        "",
        &[
            "!sh \"$XDG_STATE_HOME/spawn.sh\"",
            "#jobs",
            "#exit",
            "#new",
            "#new",
            "#jobs",
        ],
        "dumb",
        false,
    );

    assert!(
        screen.contains("spell job 2 · quick ended · exit 3"),
        "{screen}"
    );
    assert_eq!(screen.matches("quick ended").count(), 1, "{screen}");
    assert!(
        screen.contains("spell job 1 · hang a · running "),
        "{screen}"
    );
    assert!(
        screen.contains(
            "Still running: spell job 1 · hang a. A new conversation stops it: #new again to go on."
        ),
        "{screen}"
    );
    assert!(
        screen
            .contains("Still running: 1 spell (#jobs). Leaving stops them: #exit again to leave."),
        "{screen}"
    );
    assert_eq!(
        screen.matches("Started a new conversation.").count(),
        1,
        "{screen}"
    );
    assert!(screen.contains("No turns in the background."), "{screen}");
    let pid = std::fs::read_to_string(home.path().join("pid")).unwrap();
    let stat = format!("/proc/{}/stat", pid.trim());
    let started = std::time::Instant::now();
    // Gone, or a zombie until its parent reaps it.
    while std::fs::read_to_string(&stat).is_ok_and(|stat| !stat.contains(") Z ")) {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "still running"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// `parolsh mcp --spells` runs a spell's script where the user's commands
/// run, as Parolsh's directory says, with its arguments as they are.
#[test]
fn parolsh_mcp_casts_a_spell() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let spell = home.path().join("parolsh/spells/where");
    std::fs::create_dir_all(&spell).unwrap();
    std::fs::write(
        spell.join("spell.toml"),
        "description = \"Where\"\nrun = \"run.sh\"\nargs = [{ name = \"a\" }]\n",
    )
    .unwrap();
    let script = spell.join("run.sh");
    std::fs::write(&script, "#!/bin/sh\necho \"$1 in $(pwd)\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        home.path().join("parolsh/config.toml"),
        "shell = [\"bash\", \"-c\"]\n",
    )
    .unwrap();
    let here = home.path().join("here");
    let work = home.path().join("work");
    std::fs::create_dir_all(&here).unwrap();
    std::fs::create_dir(&work).unwrap();
    std::fs::write(here.join("cwd"), work.to_str().unwrap()).unwrap();

    let mut server = parolsh()
        .args(["mcp", "--spells", "--here"])
        .arg(&here)
        .env("XDG_CONFIG_HOME", home.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"cast_spell","arguments":{"name":"where","args":["it's $HOME"]}}}"#,
    ];
    writeln!(server.stdin.take().unwrap(), "{}", requests.join("\n")).unwrap();
    let output = server.wait_with_output().unwrap();
    let replies: Vec<serde_json::Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "parolsh-spells");
    assert_eq!(
        replies[1]["result"]["content"][0]["text"],
        format!("exit 0\nit's $HOME in {}\n", work.display())
    );
}

/// `parolsh mcp` answers MCP over stdio: the tools, and a search in the
/// project's sessions.
#[test]
fn parolsh_mcp_serves_the_history() {
    use std::io::Write;
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["why does it retry"], "dumb", false);

    let mut server = parolsh()
        .args(["mcp", "--db"])
        .arg(home.path().join("parolsh/history.db"))
        .args(["--project", env!("CARGO_MANIFEST_DIR")])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"search_history","arguments":{"query":"retry"}}}"#,
    ];
    writeln!(server.stdin.take().unwrap(), "{}", requests.join("\n")).unwrap();
    let output = server.wait_with_output().unwrap();
    let replies: Vec<serde_json::Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(
        replies[0]["result"]["serverInfo"]["name"],
        "parolsh-history"
    );
    let found = replies[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(found.contains("why does it [retry]"), "{found}");
}

/// `--continue` goes back to the project's last session and `--resume N` to
/// session N, before the first prompt: the agent is in its old conversation.
#[test]
fn the_resume_and_continue_flags_go_back_at_start() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["hello"], "dumb", false);
    // The next runs' own conversations start at s10: only a resume gives s1.
    set_agent_args(home.path(), &["--sessions-from", "10"]);

    for flags in ["--continue", "--resume 1"] {
        let screen = run_in(home.path(), flags, &["who"], "dumb", false);
        assert!(screen.contains("Resumed session 1"), "{flags}: {screen}");
        assert!(screen.contains("[s1|default|"), "{flags}: {screen}");
        assert!(!screen.contains("[s10|"), "{flags}: {screen}");
    }

    let screen = run_in(home.path(), "--resume 9", &[], "dumb", false);
    assert!(
        screen.contains("parolsh: no session 9, see #sessions all"),
        "{screen}"
    );
    let empty = fake_agent_home_with(&[]);
    let screen = run_in(empty.path(), "--continue", &[], "dumb", false);
    assert!(
        screen.contains("parolsh: no session saved in this project yet"),
        "{screen}"
    );
}

/// On an ANSI terminal the answer is laid out for reading: `✦` before its
/// first line, the others indented, broken between words at the terminal's
/// width (80 here), and a blank line before the summary.
#[test]
fn the_answer_is_marked_wrapped_and_set_apart() {
    let message = "explain in a few long sentences how the retry logic of the payment \
                   client works and why its timeout was changed last week";
    let screen = with_fake_agent_on("", &[message], "xterm-256color");

    // The fake agent answers "[<session>|<mode>|<cwd>] <message>".
    let answer = &screen[screen.find("✦ [s1|default|").expect(&screen)..];
    let lines: Vec<&str> = answer.lines().collect();
    let end = lines.iter().position(|line| line.is_empty()).expect(answer);
    assert!(end >= 2, "not wrapped: {answer}");
    assert!(lines[end + 1].starts_with("✓ 1 tool call"), "{answer}");
    let words: Vec<&str> = message.split_whitespace().collect();
    for line in &lines[1..end] {
        assert!(
            line.starts_with("  ") && !line.starts_with("   "),
            "{line:?}"
        );
        assert!(line.chars().count() < 80, "{line:?}");
        // Whole words only: none was cut at the edge.
        for word in line.split_whitespace() {
            assert!(words.contains(&word), "{word:?} in {line:?}");
        }
    }
    assert!(lines[end - 1].ends_with("last week"), "{answer}");
}

const WIPE: &str = "\x1b[H\x1b[2J\x1b[3J";

/// What the terminal shows after the last wipe, without escape sequences.
fn after_wipe(output: &str) -> String {
    let after = &output[output.rfind(WIPE).expect("not wiped") + WIPE.len()..];
    let mut plain = String::new();
    let mut chars = after.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            plain.push(c);
        }
    }
    plain
}

/// `#redraw` wipes the terminal and shows the last exchanges again, from the
/// history; `#redraw 1` only the last. `Ctrl+L` does the same and keeps the
/// line being typed.
#[test]
fn redraw_wipes_and_shows_the_last_exchanges_again() {
    let home = fake_agent_home_with(&[]);
    let lines = ["first question", "perm", "1", "#redraw"];
    let shown = after_wipe(&run_in(home.path(), "", &lines, "xterm-256color", true));

    let expected = [
        "✦ first question\n",
        "• Read README.md\n",
        "] first question\n",
        "✦ perm\n",
        "asks: Writing to notes.txt\n",
        "→ Allow once\n",
        "✦ chose:allow-once\n",
    ];
    let mut rest = shown.as_str();
    for line in expected {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("missing or out of order: {line:?}\n{shown}"));
        rest = &rest[at + line.len()..];
    }

    let home = fake_agent_home_with(&[]);
    let lines = ["first question", "second question", "#redraw 1"];
    let shown = after_wipe(&run_in(home.path(), "", &lines, "xterm-256color", true));
    assert!(shown.contains("✦ second question\n"), "{shown}");
    assert!(!shown.contains("first question"), "{shown}");

    let home = fake_agent_home_with(&[]);
    let lines = ["first question", "key:half typed", "key:\\x0c", "key:\\r"];
    let output = run_in(home.path(), "", &lines, "xterm-256color", true);
    assert_eq!(output.matches(WIPE).count(), 1, "{output:?}");
    let shown = after_wipe(&output);
    assert!(shown.contains("✦ first question\n"), "{shown}");
    // The line typed before Ctrl+L is still there, and Enter sends it.
    assert!(shown.contains("] half typed\n"), "{shown}");
}

/// A conversation that is not saved has nothing to show again: `#redraw`
/// only wipes.
#[test]
fn redraw_of_a_private_conversation_only_wipes() {
    let home = fake_agent_home_with(&[]);
    let lines = ["#new private", "secret plan", "#redraw"];
    let shown = after_wipe(&run_in(home.path(), "", &lines, "xterm-256color", true));

    assert!(!shown.contains("secret"), "{shown}");
}

/// Going back to a session shows where it was: its last exchanges, before
/// the prompt.
#[test]
fn a_resumed_session_shows_its_last_exchanges() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["what is the plan"], "dumb", false);

    let screen = run_in(home.path(), "--continue", &[], "dumb", false);
    let at = screen.find("Resumed session 1").expect(&screen);
    let before = &screen[..at];
    assert!(before.contains("✦ what is the plan\n"), "{screen}");
    assert!(before.contains("] what is the plan\n"), "{screen}");
}

/// A session of shell commands only has no conversation for the agent to go
/// back to (it keeps one from its first message): `#resume` shows its
/// commands and goes on with it, without asking the agent. `#sessions` names
/// it by its first command.
#[test]
fn a_session_of_commands_only_is_continued_without_the_agent() {
    // An agent that would fail a resume: it must not be asked.
    let home = fake_agent_home_with(&["--forgets"]);
    run_in(
        home.path(),
        "",
        &["!echo first", "!echo second"],
        "dumb",
        false,
    );

    let lines = ["#sessions", "#resume 1", "hello", "#sessions"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        screen.contains("2 entries  (commands only) !echo first"),
        "{screen}"
    );
    let resumed = &screen[screen.find("#resume 1").unwrap()..];
    let said = resumed
        .find("Continued session 1: it has only shell commands")
        .expect(&screen);
    // Its commands are shown first, then the conversation goes on in it.
    for line in ["!echo first · exit 0", "!echo second · exit 0"] {
        assert!(resumed[..said].contains(line), "missing {line}\n{resumed}");
    }
    assert!(!screen.contains("cannot resume"), "{screen}");
    assert!(resumed.contains("] hello\n"), "{resumed}");
    // One session, now with a message: named by it.
    let after = &screen[screen.rfind("#sessions").unwrap()..];
    assert!(after.contains("*    1 "), "{after}");
    assert!(after.contains("  hello"), "{after}");
    assert!(!after.contains("(commands only)"), "{after}");
}

/// When the agent no longer has a conversation, `#resume` says so in one
/// line, and where what Parolsh saved of it is.
#[test]
fn a_conversation_the_agent_forgot_is_said_plainly() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["hello"], "dumb", false);
    set_agent_args(home.path(), &["--forgets"]);

    let screen = run_in(home.path(), "", &["#resume 1"], "dumb", false);

    assert!(
        screen.contains(
            "parolsh: cannot resume session 1: the agent no longer has that conversation. \
             #audit 1 shows what Parolsh saved of it"
        ),
        "{screen}"
    );
    assert!(!screen.contains("Resource not found"), "{screen}");
    assert!(!screen.contains("\"uri\""), "{screen}");
}

/// The line that ends a turn says how full the agent's context is and what
/// the conversation cost so far, and `#sessions` what each session used: the
/// sum of its turns, kept in the history.
#[test]
fn usage_is_shown_with_each_turn_and_added_up_per_session() {
    let home = fake_agent_home_with(&["--cost"]);
    let lines = ["usage", "usage", "#sessions"];
    let screen = run_in(home.path(), "", &lines, "xterm-256color", false);

    // The agent's cost is a running total.
    let first = screen.find("s · 24k of 1M (2%) · $0.35").expect(&screen);
    let second = screen.find("s · 24k of 1M (2%) · $0.70").expect(&screen);
    assert!(first < second, "{screen}");
    // Two turns of 2 + 8 + 5 + 11913 + 11970 tokens.
    let listed = |screen: &str| {
        let line = screen
            .lines()
            .find(|line| line.contains(" entries "))
            .expect(screen);
        assert!(line.contains(" 48k tok    $0.70  usage"), "{line}");
    };
    listed(&screen);
    listed(&run_in(home.path(), "", &["#sessions"], "dumb", false));
}

/// An agent that reports no usage leaves the summary and `#sessions` as they
/// were, and one that gives no cost has tokens only.
#[test]
fn usage_is_left_out_when_the_agent_does_not_report_it() {
    let home = fake_agent_home_with(&[]);
    let screen = run_in(
        home.path(),
        "",
        &["hello", "#sessions"],
        "xterm-256color",
        false,
    );
    assert!(screen.contains("✓ 1 tool call · 0s\n"), "{screen}");
    assert!(!screen.contains(" tok "), "{screen}");

    let screen = run_in(
        home.path(),
        "",
        &["#new", "usage", "#sessions"],
        "xterm-256color",
        false,
    );
    assert!(screen.contains("s · 24k of 1M (2%)\n"), "{screen}");
    let line = screen
        .lines()
        .find(|line| line.contains(" tok "))
        .expect(&screen);
    assert!(line.contains(" 24k tok ") && !line.contains('$'), "{line}");
}

/// A compaction is said in one line, with the context's size before and
/// after, in place of the agent's tool call; and it is in the record, so
/// that a later look at the session shows where it happened.
#[test]
fn a_compaction_is_said_and_kept_in_the_record() {
    let home = fake_agent_home_with(&[]);
    let lines = ["usage", "/compact", "/compact codex", "/compact opencode"];
    let screen = run_in(home.path(), "", &lines, "xterm-256color", false);

    // OpenCode says neither the sizes nor the time.
    assert!(screen.contains("Compacted (0.0s)\n"), "{screen}");
    // Claude gives the sizes and the time; for Codex they are the context's.
    assert!(
        screen.contains("Compacted: 24k → 5k tokens (6.8s)\n"),
        "{screen}"
    );
    assert!(
        screen.contains("Compacted: 5k → 5k tokens (0.0s)\n"),
        "{screen}"
    );
    assert!(!screen.contains("Compact conversation"), "{screen}");
    // The context after it, on the turn's summary.
    assert!(screen.contains("s · 5k of 1M (1%)\n"), "{screen}");

    let audit = run_in(home.path(), "", &["#audit 1"], "dumb", false);
    assert!(
        audit.contains("conversation compacted: 24k → 5k tokens"),
        "{audit}"
    );
}

/// The prompt says how full the context is only when it fills up: on its
/// right, from 75%.
#[test]
fn the_prompt_warns_when_the_context_fills_up() {
    let output = raw_output(&["full 50", "full 82", "full 95"]);

    assert!(!output.contains("ctx 50%"), "{output:?}");
    assert!(output.contains("\x1b[33mctx 82%"), "{output:?}");
    assert!(output.contains("\x1b[31mctx 95%"), "{output:?}");
}

/// The number of sessions `#sessions` lists.
fn sessions_listed(screen: &str) -> usize {
    screen
        .lines()
        .filter(|line| line.contains(" entries "))
        .count()
}

/// Ctrl+Z during a turn sends it to the background: the prompt comes back,
/// and the conversation goes on in a copy that ends before that turn's
/// message. When the turn ends its answer is shown, its entries go to the end
/// of the session, and the agent is told with the next message.
#[test]
fn ctrl_z_sends_the_turn_to_the_background_and_its_answer_comes_back() {
    let home = fake_agent_home_with(&["--fork-upto"]);
    let lines = [
        "hello",
        "nap 4",
        "key:\\x1a",
        "fork",
        "wait:3",
        "blocks now",
        "#sessions",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);

    let sent = screen.find("[1] in the background: nap 4").expect(&screen);
    // A copy of the conversation, up to the answer to "hello".
    let copy = screen.find(r#"{"of": "s1", "upTo": "m1"}"#).expect(&screen);
    // On a line of its own, below the prompt it interrupted.
    let done = screen.find("\n[1] done: nap 4\nnapped 4\n").expect(&screen);
    assert!(sent < copy && copy < done, "{screen}");
    // The agent here was not told of that request: it is, with its answer.
    let told = &screen[screen.find("✦ blocks now").expect(&screen)..];
    assert!(
        told.contains(r"The request:\nnap 4\n\nIts answer:\nnapped 4"),
        "{told}"
    );
    // One session, with the turn's entries after what was said meanwhile.
    assert_eq!(sessions_listed(&screen), 1, "{screen}");
    let audit = run_in(home.path(), "", &["#audit 1"], "dumb", false);
    let order: Vec<usize> = [
        "fake: hello",
        "fake: fork",
        "fake: nap 4",
        "Nap",
        "napped 4",
    ]
    .iter()
    .map(|text| {
        audit
            .find(text)
            .unwrap_or_else(|| panic!("no {text} in {audit}"))
    })
    .collect();
    assert!(order.is_sorted(), "{audit}");
    // Told once.
    let again = run_in(
        home.path(),
        "",
        &["#resume 1", "blocks again"],
        "dumb",
        false,
    );
    let again = &again[again.rfind("blocks again").expect(&again)..];
    assert!(again.starts_with("blocks again\n[]\n"), "{again}");
}

/// An agent that only copies a whole conversation has that turn's request in
/// the copy: it is told not to work on it. One that cannot copy starts a new
/// conversation.
#[test]
fn the_conversation_goes_on_as_the_agent_can_copy_it() {
    let lines = [
        "hello",
        "nap 3",
        "key:\\x1a",
        "blocks now",
        "fork",
        "wait:2",
    ];

    let whole = with_fake_agent_args(&["--fork"], &lines);
    assert!(whole.contains(r#"{"of": "s1", "upTo": null}"#), "{whole}");
    assert!(whole.contains("do not work on it here"), "{whole}");
    assert!(whole.contains(r"The request:\nnap 3"), "{whole}");

    let none = with_fake_agent_args(&[], &lines);
    assert!(
        none.contains("The conversation here is a new one."),
        "{none}"
    );
    assert!(none.contains("\nnull\n"), "{none}");
    assert!(!none.contains("do not work on it here"), "{none}");
    assert!(none.contains("[1] done: nap 3\nnapped 3\n"), "{none}");
}

fn with_fake_agent_args(args: &[&str], lines: &[&str]) -> String {
    let home = fake_agent_home_with(args);
    run_in(home.path(), "", lines, "dumb", false)
}

/// `#jobs` lists the turns in the background, `#fg` waits for one, and
/// `#exit` does not leave the first time while one runs.
#[test]
fn background_turns_are_listed_waited_for_and_keep_parolsh_from_leaving() {
    let lines = [
        "nap 6",
        "key:\\x1a",
        "#jobs",
        "#exit",
        "#fg",
        "wait:4",
        "#jobs",
    ];
    let screen = with_fake_agent_args(&[], &lines);

    // What it asked, what the agent is doing, and for how long.
    let listed = screen
        .lines()
        .find(|line| line.starts_with("[1] nap 6 · Running: Nap ("))
        .expect(&screen);
    assert!(listed.contains("s) · 1 tool call · 0:0"), "{listed}");
    assert!(
        screen.contains(
            "Still running: 1 turn in the background (#jobs). \
             Leaving stops them: #exit again to leave."
        ),
        "{screen}"
    );
    // Parolsh stayed: `#fg` waited for the turn and showed its answer.
    let waited = &screen[screen.find("#fg").expect(&screen)..];
    assert!(waited.contains("[1] done: nap 6\nnapped 6\n"), "{waited}");
    assert!(waited.contains("No turns in the background."), "{waited}");

    // Twice in a row leaves.
    let screen = with_fake_agent_args(&[], &["nap 30", "key:\\x1a", "#exit", "#exit", "echo left"]);
    assert_eq!(screen.matches("Still running").count(), 1, "{screen}");
    assert!(screen.contains("\nleft\n"), "{screen}");
}

/// Ctrl+C while waiting with `#fg` cancels the turn, and Ctrl+Z goes back to
/// the prompt, leaving it running. A cancelled turn is not handed over.
#[test]
fn a_background_turn_is_cancelled_from_fg() {
    let lines = [
        "slow",
        "key:\\x1a",
        "#fg",
        "key:\\x1a",
        "#jobs",
        "#fg 1",
        "key:\\x03",
        "blocks now",
    ];
    let screen = with_fake_agent_args(&[], &lines);

    let back = &screen[screen.find("#fg").expect(&screen)..];
    assert!(back.contains("[1] in the background: slow"), "{back}");
    assert!(back.contains("[1] slow · Writing · 0:0"), "{back}");
    assert!(back.contains("[1] cancelled: slow"), "{back}");
    assert!(!screen.contains("no such turn"), "{screen}");
    // What it wrote before the cancel ("working") is not an answer: the
    // agent is not told of it.
    let told = &screen[screen.rfind("blocks now").expect(&screen)..];
    assert!(told.starts_with("blocks now\n[]\n"), "{told}");
}

/// What a background turn asks is asked at the prompt, saying which turn
/// asks, and the answer goes to it.
#[test]
fn a_background_turn_asks_its_permission_at_the_prompt() {
    let lines = ["nap 2 perm", "key:\\x1a", "wait:2", "1", "wait:1"];
    let screen = with_fake_agent_args(&[], &lines);

    let asks = screen
        .find("── background turn 1: nap 2 perm ──")
        .expect(&screen);
    let request = screen
        .find("Permission requested: Writing to notes.txt")
        .expect(&screen);
    let done = screen.find("[1] done: nap 2 perm").expect(&screen);
    let end = screen
        .find("── end of background turn 1's question ──")
        .expect(&screen);
    assert!(asks < request && request < end && end < done, "{screen}");
    assert!(screen[done..].contains("napped 2 chose:"), "{screen}");
}

/// A turn that ends after the conversation it left was replaced stays a
/// session of its own, and its answer is not given to the new conversation.
#[test]
fn a_background_turn_of_another_conversation_stays_its_own_session() {
    let home = fake_agent_home_with(&["--fork-upto"]);
    let lines = [
        "hello",
        "nap 3",
        "key:\\x1a",
        "#new",
        "wait:3",
        "blocks now",
        "#sessions",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);

    assert!(screen.contains("[1] done: nap 3\nnapped 3\n"), "{screen}");
    assert!(
        screen.contains("It is session 2 in the history: #audit 2 shows it."),
        "{screen}"
    );
    assert!(!screen.contains("Its answer"), "{screen}");
    assert_eq!(sessions_listed(&screen), 3, "{screen}");
}

/// The prompt says on its right how many turns run in the background.
#[test]
fn the_prompt_counts_the_background_turns() {
    let output = raw_output(&["nap 5", "key:\\x1a", "wait:1"]);

    assert!(output.contains("1 job"), "{output:?}");
}

/// What a background turn asks does not interrupt the turn you are in: it
/// is said to be waiting, and asked when that turn ends.
#[test]
fn a_background_question_waits_for_the_turn_in_the_foreground() {
    // The first turn asks after 5 seconds, during the second one's 6.
    let lines = ["nap 5 perm", "key:\\x1a", "nap 6", "wait:6", "1", "wait:1"];
    let screen = with_fake_agent_args(&[], &lines);

    let waiting = screen
        .find("(job 1 is waiting for you: asked when this turn ends)")
        .expect(&screen);
    let answered = screen.find("napped 6").expect(&screen);
    let asked = screen
        .find("── background turn 1: nap 5 perm ──")
        .expect(&screen);
    assert!(waiting < answered && answered < asked, "{screen}");
    assert!(screen[asked..].contains("napped 5 chose:"), "{screen}");
}

/// `@path` starts where your commands run, the directory the prompt shows,
/// not at the agent's: after a `cd` took them apart, the file linked is the
/// one there, and the agent gets its path in full in the text too.
#[test]
fn a_mention_starts_where_the_commands_run() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/inner.txt"), "").unwrap();
    std::fs::write(root.join("top.txt"), "").unwrap();
    let cd = format!("#cd {}", root.display());
    let home = fake_agent_home_with(&[]);

    // Together: the text goes as typed.
    let lines = [cd.as_str(), "see @top.txt", "blocks @top.txt"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(screen.contains("] see @top.txt\n"), "{screen}");
    let link = format!(r#"["top.txt file://{}/top.txt"]"#, root.display());
    assert!(screen.contains(&link), "{screen}");

    // Apart: `inner.txt` is in the commands' directory only.
    let lines = [
        cd.as_str(),
        "!cd sub",
        "?see @inner.txt",
        "?blocks @inner.txt",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    let sent = format!("] see @{}/sub/inner.txt\n", root.display());
    assert!(screen.contains(&sent), "{screen}");
    let link = format!(r#"["inner.txt file://{}/sub/inner.txt"]"#, root.display());
    assert!(screen.contains(&link), "{screen}");
}

/// Claude and Codex send a free-text "Other" field after each of their
/// questions. It is not asked as a question of its own: a number chooses, and
/// what is typed instead, or after the number, goes to that field.
#[test]
fn a_questions_other_field_is_not_asked_on_its_own() {
    let screen = with_fake_agent_args(&[], &["questions", "1", "2, keep the tests"]);

    // Two questions, two prompts.
    assert_eq!(screen.matches("Choose a number").count(), 2, "{screen}");
    assert!(!screen.contains("\n  Other\n"), "{screen}");
    assert!(!screen.contains("Answer:"), "{screen}");
    let content = r#""content": {"question_0": "Proper", "question_1": "All three", "question_1_custom": "keep the tests"}"#;
    assert!(screen.contains(content), "{screen}");
}

/// A configuration whose `clipboard` writes what is copied to a file, and
/// that file.
fn home_with_clipboard() -> (tempfile::TempDir, std::path::PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let clip = home.path().join("clip");
    std::fs::create_dir(home.path().join("parolsh")).unwrap();
    let config = format!(
        "clipboard = [\"sh\", \"-c\", \"cat > '{}'\"]\ndefault_agent = \"fake\"\n\
         [agents.fake]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\n",
        clip.display()
    );
    std::fs::write(home.path().join("parolsh/config.toml"), config).unwrap();
    (home, clip)
}

/// `#copy` puts the last answer on the clipboard as the agent wrote it: its
/// markdown, without the mark, the indent and the wrapping of the screen.
/// `#copy code` only its last code block, `#copy 2` the answer before.
#[test]
fn copy_gives_the_answer_as_the_agent_wrote_it() {
    let (home, clip) = home_with_clipboard();
    let copied = |lines: &[&str]| {
        let screen = run_in(home.path(), "", lines, "xterm-256color", false);
        (screen, std::fs::read_to_string(&clip).unwrap_or_default())
    };

    let (screen, text) = copied(&["md", "code", "#copy"]);
    // On screen it is laid out, in 80 columns here.
    assert!(
        screen.contains("✦ Run the tests, with a long explanation"),
        "{screen}"
    );
    assert_eq!(
        text,
        "Run the tests, with a long explanation of why they matter here:\n\n```bash\ncargo test\n```"
    );
    assert!(
        screen.contains("The last answer is on the clipboard (5 lines, with sh)."),
        "{screen}"
    );

    let (screen, text) = copied(&["md", "code", "#copy code"]);
    assert_eq!(text, "cargo test\n");
    assert!(
        screen.contains("The last code block of the last answer is on the clipboard (1 line"),
        "{screen}"
    );

    let (_, text) = copied(&["md", "code", "#copy 2"]);
    assert_eq!(text, "- **bold** and `code`\n## Title");

    // Alt+C is `#copy`.
    let (screen, text) = copied(&["md", "key:\\x1bc"]);
    assert_eq!(text, "- **bold** and `code`\n## Title");
    assert!(
        screen.contains("The last answer is on the clipboard"),
        "{screen}"
    );
}

/// `#raw` prints the answer without the layout, to select it; and both say
/// when there is nothing to give.
#[test]
fn raw_prints_the_answer_without_the_layout() {
    let (home, clip) = home_with_clipboard();
    let lines = ["#copy", "md", "#raw", "#copy code", "#raw 5"];
    let screen = run_in(home.path(), "", &lines, "xterm-256color", false);

    assert!(
        screen.contains("parolsh: the agent has not answered yet in this run"),
        "{screen}"
    );
    let raw = &screen[screen.find("#raw").expect(&screen)..];
    assert!(raw.contains("\n- **bold** and `code`\n## Title\n"), "{raw}");
    assert!(
        screen.contains("parolsh: the last answer has no code block"),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: there is only one answer in this run"),
        "{screen}"
    );
    assert!(!clip.exists(), "nothing was copied");
}

/// Tab after `/` completes the agent's own commands, from the list the agent
/// sends: at once when one matches, in a menu with what the agent says of
/// each otherwise. In shell mode, after `?`.
#[test]
fn tab_completes_the_agents_own_commands() {
    let lines = [
        "key:/rev\\t",
        "key:\\r",
        "key:/co\\t",
        "key:\\x03",
        "!",
        "key:?/cos\\t",
        "key:\\r",
    ];
    let screen = with_fake_agent_on("", &lines, "xterm-256color");

    // One match: completed, and sent as typed.
    assert!(screen.contains("] /review\n"), "{screen}");
    // Several: each with its description, and the hint for its argument.
    assert!(
        screen.contains("/compact  Compact the conversation ([instructions])"),
        "{screen}"
    );
    assert!(
        screen.contains("/cost     Show what the session cost"),
        "{screen}"
    );
    assert!(screen.contains("] /cost\n"), "{screen}");
}

/// A project directory with a session in it: `message` was sent there, in
/// the history of `home`.
fn session_in(home: &std::path::Path, message: &str) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join(".parolsh")).unwrap();
    let cd = format!("#cd {}", project.path().display());
    run_in(home, "", &[cd.as_str(), message], "dumb", false);
    project
}

/// `#sessions <text>` finds the sessions of this project where the text was
/// said; `#sessions all` lists those of every project, with their directory,
/// and `#sessions all <text>` searches them.
#[test]
fn sessions_are_found_by_their_text_here_or_in_every_project() {
    let home = fake_agent_home_with(&[]);
    let billing = session_in(home.path(), "the billing rewrite is called falcon");
    let wallet = session_in(home.path(), "why does the wallet retry twice");
    let here = format!("#cd {}", wallet.path().display());
    let lines = [
        here.as_str(),
        "!echo falcon is not said to the agent",
        "#sessions retry",
        "#sessions falcon",
        "#sessions all",
        "#sessions all falcon",
        "#sessions nothing-has-this",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    let after = |command: &str| {
        let from = screen.rfind(&format!("✦ {command}\n")).expect(&screen);
        let rest = &screen[from + command.len() + 5..];
        rest[..rest.find("[fake").unwrap_or(rest.len())].to_string()
    };

    // In this project: the session, and the line the text is in.
    let found = after("#sessions retry");
    assert_eq!(sessions_listed(&found), 1, "{found}");
    assert!(
        found.contains("you: why does the wallet [retry] twice"),
        "{found}"
    );
    // Your commands are searched too, and said to be commands.
    let found = after("#sessions falcon");
    assert_eq!(sessions_listed(&found), 1, "{found}");
    assert!(
        found.contains("command: echo [falcon] is not said"),
        "{found}"
    );

    // Every project: both, each with its directory.
    let all = after("#sessions all");
    assert_eq!(sessions_listed(&all), 3, "{all}");
    let name = |dir: &tempfile::TempDir| {
        dir.path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()
    };
    assert!(
        all.contains(&name(&billing)) && all.contains(&name(&wallet)),
        "{all}"
    );
    let found = after("#sessions all falcon");
    assert_eq!(sessions_listed(&found), 2, "{found}");
    assert!(
        found.contains("you: the billing rewrite is called [falcon]"),
        "{found}"
    );

    assert!(
        after("#sessions nothing-has-this").contains(
            "No session of this project has `nothing-has-this`. \
             #sessions all nothing-has-this looks in every project."
        ),
        "{screen}"
    );
}

/// `#resume <n>` for a session of another project says what it is and asks
/// before going there; `#audit <n>` only looks, and `#forget <n>` stays kept
/// to this project.
#[test]
fn a_session_of_another_project_is_resumed_after_asking() {
    let home = fake_agent_home_with(&[]);
    let billing = session_in(home.path(), "the billing rewrite");
    let wallet = session_in(home.path(), "the wallet retries");
    let here = format!("#cd {}", wallet.path().display());
    let there = billing.path().canonicalize().unwrap();

    // Not `y`: nothing moves.
    let lines = [
        here.as_str(),
        "#audit 1",
        "#forget 1",
        "#resume 1",
        "n",
        "who",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        screen.contains("USER     → fake: the billing rewrite"),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: no session 1 in this project, see #sessions"),
        "{screen}"
    );
    let asked = screen
        .find("Session 1: \"the billing rewrite\", ")
        .expect(&screen);
    assert!(screen[asked..].contains("Go there? [y/N]"), "{screen}");
    assert!(screen.contains("Staying here."), "{screen}");
    assert!(!screen.contains("Resumed session 1"), "{screen}");
    assert!(
        !screen.contains(&format!("|{}] who", there.display())),
        "{screen}"
    );

    // `y`: there, with that project's conversation.
    let lines = [here.as_str(), "#resume 1", "y", "who"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(screen.contains("Resumed session 1"), "{screen}");
    assert!(
        screen.contains(&format!("|{}] who", there.display())),
        "{screen}"
    );

    // From the command line, in any directory, asking too.
    let screen = run_in(home.path(), "--resume 1", &["y", "who"], "dumb", false);
    assert!(screen.contains("Go there? [y/N]"), "{screen}");
    assert!(screen.contains("Resumed session 1"), "{screen}");
}

/// `#resume <text>` opens the one session that has the text, and lists them
/// when several do. A session whose directory is gone is not resumed.
#[test]
fn a_session_is_resumed_by_its_text() {
    let home = fake_agent_home_with(&[]);
    let project = session_in(home.path(), "the retry logic of the client");
    let here = format!("#cd {}", project.path().display());
    run_in(
        home.path(),
        "",
        &[here.as_str(), "the timeout of the client"],
        "dumb",
        false,
    );

    let lines = [
        here.as_str(),
        "#resume retry",
        "#resume client",
        "#resume nothing-has-this",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(screen.contains("Resumed session 1"), "{screen}");
    assert!(
        screen.contains("Several sessions have `client`: #resume <n> for the one you want."),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: no session of this project has `nothing-has-this`"),
        "{screen}"
    );

    // From elsewhere: `all`, and the question.
    let lines = ["#resume retry", "#resume all retry", "y"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        screen.contains("#resume all retry looks in every project"),
        "{screen}"
    );
    assert!(screen.contains("Go there? [y/N]"), "{screen}");
    assert!(screen.contains("Resumed session 1"), "{screen}");

    let gone = project.path().to_path_buf();
    drop(project);
    let screen = run_in(home.path(), "", &["#resume 1", "#audit 1"], "dumb", false);
    assert!(
        screen.contains(&format!(
            "parolsh: the directory of session 1 no longer exists ({}): #audit 1 shows it",
            gone.canonicalize().unwrap_or(gone).display()
        )),
        "{screen}"
    );
    assert!(
        screen.contains("USER     → fake: the retry logic"),
        "{screen}"
    );
}

/// Tab after `#resume`, `#audit` and `#forget` lists this project's sessions
/// with their titles, to pick one instead of typing its number.
#[test]
fn tab_lists_the_sessions_to_pick_one() {
    let home = fake_agent_home_with(&[]);
    run_in(home.path(), "", &["the retry logic"], "dumb", false);
    run_in(home.path(), "", &["the timeout"], "dumb", false);

    let lines = ["key:#resume \\t", "key:\\x03", "key:#audit 1\\t", "key:\\r"];
    let screen = run_in(home.path(), "", &lines, "xterm-256color", false);

    assert!(screen.contains("  fake  the timeout"), "{screen}");
    assert!(screen.contains("  fake  the retry logic"), "{screen}");
    // One match goes into the line.
    assert!(
        screen.contains("USER     → fake: the retry logic"),
        "{screen}"
    );
}

/// One of the agent's history tools, as its server answers it: `parolsh mcp`
/// for this project, with `flags`.
fn agent_tool(home: &std::path::Path, flags: &[&str], name: &str, arguments: &str) -> String {
    use std::io::Write;
    let mut server = parolsh()
        .args(["mcp", "--db"])
        .arg(home.join("parolsh/history.db"))
        .args(["--project", env!("CARGO_MANIFEST_DIR")])
        .args(flags)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let request = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    );
    writeln!(server.stdin.take().unwrap(), "{request}").unwrap();
    let output = server.wait_with_output().unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The agent's history tools only return this project's sessions. `#share
/// <n>` gives the agent of this conversation one of another project: its
/// server then returns it, to that conversation only.
#[test]
fn a_session_of_another_project_is_shared_with_the_agent() {
    let home = fake_agent_home_with(&[]);
    let _billing = session_in(home.path(), "the billing rewrite is called falcon");
    let lines = ["#share", "#share 1", "#share", "#share 9", "mcp"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);

    assert!(
        screen.contains("No session of another project is shared with this conversation."),
        "{screen}"
    );
    let shared = screen
        .find("The agent of this conversation can now read it with its history tools.")
        .expect(&screen);
    // Said when it is shared, and listed by `#share` afterwards.
    let named = "Session 1: \"the billing rewrite is called falcon\", ";
    assert!(screen[..shared].contains(named), "{screen}");
    assert!(screen[shared..].contains(named), "{screen}");
    assert!(
        screen.contains("parolsh: no session 9, see #sessions all"),
        "{screen}"
    );

    // The conversation's server has a token; the session is read under it.
    let after = &screen[screen.find("\"--shares\", \"").expect(&screen) + 13..];
    let token = &after[..after.find('"').expect(after)];
    let session = r#"{"session": 1}"#;
    let read = agent_tool(home.path(), &["--shares", token], "get_session", session);
    assert!(
        read.contains("the billing rewrite is called falcon"),
        "{read}"
    );
    let found = agent_tool(
        home.path(),
        &["--shares", token],
        "search_history",
        r#"{"query": "falcon"}"#,
    );
    assert!(found.starts_with("session 1 · entry 0"), "{found}");

    // Another conversation, and one without a token, are told how to get it.
    for flags in [&["--shares", "another-conversation"][..], &[]] {
        let refused = agent_tool(home.path(), flags, "get_session", session);
        assert!(refused.contains("the user has not shared it"), "{refused}");
        assert!(refused.contains("`#share 1`"), "{refused}");
    }
}

/// A conversation without history tools has nothing to share a session with,
/// and a session of this project needs no sharing.
#[test]
fn share_says_when_there_is_nothing_to_do() {
    let home = fake_agent_home_with(&[]);
    let _billing = session_in(home.path(), "the billing rewrite");
    run_in(home.path(), "", &["a session here"], "dumb", false);

    let lines = ["#share 2", "#new private", "#share 1"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        screen.contains("Session 2 is of this project: the agent can already read it."),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: the agent has no history tools in this conversation"),
        "{screen}"
    );
}

/// `#sessions agent` lists the conversations the agent itself has here,
/// also those it had outside Parolsh; `#resume agent <text>` goes back to
/// one by its title or its id. The agent replays it, and it is a session of
/// Parolsh from then on, with what was replayed.
#[test]
fn a_conversation_the_agent_had_elsewhere_is_resumed_and_recorded() {
    let home = fake_agent_home_with(&["--list"]);
    let lines = [
        "#sessions agent",
        "#resume agent greeting",
        "#resume agent nothing-has-this",
        "#resume agent crashing",
        "and now?",
        "#sessions agent",
    ];
    let screen = run_in(home.path(), "", &lines, "dumb", false);

    // Not in Parolsh's history yet: a dot, the start of its id, its title.
    assert!(
        screen.contains("  ext-1aaa  Fix the crashing api\n"),
        "{screen}"
    );
    assert!(screen.contains("     ·  "), "{screen}");
    // Two have that title: listed, to pick one by its id.
    assert!(
        screen.contains("Several have `greeting`: give more of the title, or the id before it."),
        "{screen}"
    );
    assert!(
        screen.contains("parolsh: the agent has no conversation with `nothing-has-this`"),
        "{screen}"
    );
    // The replay is recorded and shown, then the conversation goes on in it.
    let resumed = &screen[screen.find("#resume agent crashing").expect(&screen)..];
    let replayed = [
        "why does the api crash?",
        "read: Read api.rs [/src/api.rs] · completed",
        "It crashes on empty input.",
        "Resumed \"Fix the crashing api\": the agent remembers that conversation.",
        "It is session 1 from now on, with what the agent replayed of it.",
        "[ext-1aaa|default|",
    ];
    let order: Vec<usize> = replayed
        .iter()
        .map(|text| {
            resumed
                .find(text)
                .unwrap_or_else(|| panic!("no {text} in {resumed}"))
        })
        .collect();
    assert!(order.is_sorted(), "{resumed}");
    // Now Parolsh's: its number in the agent's list.
    let after = &screen[screen.rfind("#sessions agent").unwrap()..];
    assert!(after.contains("     1  "), "{after}");

    // A later run: one session, whole, and not recorded twice.
    let lines = ["#resume agent ext-1", "#sessions", "#audit 1"];
    let screen = run_in(home.path(), "", &lines, "dumb", false);
    assert!(
        screen.contains("Resumed session 1: the agent remembers"),
        "{screen}"
    );
    assert_eq!(sessions_listed(&screen), 1, "{screen}");
    assert_eq!(
        screen
            .matches("USER     → fake: why does the api crash?")
            .count(),
        1
    );
    assert!(screen.contains("USER     → fake: and now?"), "{screen}");
}

/// An agent that cannot replay a conversation only reopens it, and Parolsh
/// says that it has nothing of what came before. One that does not list its
/// conversations says so.
#[test]
fn a_conversation_that_cannot_be_replayed_or_listed_is_said() {
    let home = fake_agent_home_with(&["--list", "--no-load"]);
    let screen = run_in(
        home.path(),
        "",
        &["#resume agent crashing", "#audit 1"],
        "dumb",
        false,
    );
    assert!(
        screen.contains(
            "The agent cannot replay it: Parolsh has what follows, not what came before."
        ),
        "{screen}"
    );
    assert!(!screen.contains("why does the api crash?"), "{screen}");

    let home = fake_agent_home_with(&[]);
    let screen = run_in(home.path(), "", &["#sessions agent"], "dumb", false);
    assert!(
        screen.contains("parolsh: this agent does not list its conversations"),
        "{screen}"
    );
}

/// A configuration with two agents that say who they are (`env WHO`), the
/// first being the default.
fn home_with_two_agents() -> tempfile::TempDir {
    config_home(&format!(
        "default_agent = \"first\"\n\
         [agents.first]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\nenv = {{ WHO = \"agent-one\" }}\n\
         [agents.second]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\nenv = {{ WHO = \"agent-two\" }}\n"
    ))
}

/// `--agent <name>` starts Parolsh with that agent instead of the default
/// one, the project's included, and `#cd` keeps it.
#[test]
fn the_agent_flag_starts_with_that_agent() {
    let home = home_with_two_agents();
    // A project that asks for the default agent by name.
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join(".parolsh")).unwrap();
    std::fs::write(
        project.path().join(".parolsh/config.toml"),
        "default_agent = \"first\"\n",
    )
    .unwrap();
    let cd = format!("#cd {}", project.path().display());

    let lines = ["env WHO", "#agent", cd.as_str(), "env WHO"];
    let screen = run_in(home.path(), "--agent second", &lines, "dumb", false);
    assert_eq!(screen.matches("\nagent-two").count(), 2, "{screen}");
    assert!(screen.contains("[second] "), "{screen}");
    assert!(screen.contains("\nsecond\n"), "{screen}");
    // The default one was not started first.
    assert!(!screen.contains("agent-one"), "{screen}");
    assert!(!screen.contains("[first] "), "{screen}");

    // Without the flag, the default.
    let screen = run_in(home.path(), "", &["env WHO"], "dumb", false);
    assert!(screen.contains("\nagent-one"), "{screen}");
}

/// A name that is no agent is said before anything starts, with the ones
/// that are; and the flag does not go with a session to resume, whose agent
/// is its own, nor with `-c`, which runs without one.
#[test]
fn the_agent_flag_refuses_what_it_cannot_do() {
    let home = home_with_two_agents();
    let run = |args: &[&str]| {
        let output = parolsh()
            .args(args)
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };

    let (code, said) = run(&["--agent", "nope"]);
    assert_eq!(code, Some(1), "{said}");
    assert_eq!(
        said.trim(),
        "parolsh: no agent named `nope`. Configured: first, second"
    );

    for other in [&["--continue"][..], &["--resume", "1"], &["-c", "true"]] {
        let args = [&["--agent", "second"][..], other].concat();
        let (code, said) = run(&args);
        assert_eq!(code, Some(2), "{args:?}: {said}");
        assert!(said.contains("cannot be used with"), "{args:?}: {said}");
    }
}

/// Parolsh with the fake agent working (`WHO` is `the-driver`) and a second
/// one to pair with, `nav`, started with `second` flags.
fn pairing(second: &str, lines: &[&str]) -> String {
    let config = format!(
        "default_agent = \"fake\"\n\
         [agents.fake]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"]\n\
         env = {{ WHO = \"the-driver\" }}\n\
         [agents.nav]\ncommand = \"python3\"\nargs = [\"{FAKE_AGENT}\"{second}]\n\
         env = {{ WHO = \"the-navigator\" }}\n"
    );
    screen(&config, "", lines, "dumb")
}

/// Where `text` is on `screen` from `from` on.
fn at(screen: &str, text: &str, from: usize) -> usize {
    from + screen[from..]
        .find(text)
        .unwrap_or_else(|| panic!("no `{text}` after {from}:\n{screen}"))
}

/// `#pair <agent>`: the next message is the issue, what the agent stops with
/// goes to the second agent, and what that one answers goes back to the
/// agent only after Enter. `n` keeps the next answer from it.
#[test]
fn pair_sends_what_the_second_agent_answers_to_the_agent_once_agreed() {
    let screen = pairing(
        ", \"--says\", \"Go with A.\"",
        &["#pair nav", "A or B?", "", "n", "#pair"],
    );

    let started = at(
        &screen,
        "Pairing with nav: it answers what fake says when it stops.",
        0,
    );
    let next = at(
        &screen,
        "\nYour next message is the issue, for both.\n",
        started,
    );
    // The agent works on the issue, then the second agent answers.
    let issue = at(&screen, "] A or B?", next);
    let answers = at(&screen, "── nav answers ──", issue);
    let answer = at(&screen, "\nGo with A.", answers);
    let asked = at(
        &screen,
        "Send this to fake? [Y/n], or write to nav:",
        answer,
    );
    // Enter: the agent gets the answer as its next message, and stops again.
    let sent = at(&screen, "] Go with A.", asked);
    let again = at(&screen, "── nav answers ──", sent);
    let kept = at(&screen, "Not sent: your next message goes to fake.", again);
    at(&screen, "Pairing with nav. #pair off stops it.", kept);
}

/// The second agent gets its role, the issue and only what the agent
/// answered; what is written at the gate goes to it, not to the agent.
#[test]
fn pair_tells_the_second_agent_the_issue_and_what_the_agent_stopped_with() {
    // This second agent answers what it got; `env WHO` says which it is.
    let screen = pairing("", &["#pair nav", "add a retry", "env WHO", "n"]);

    let answers = screen.find("── nav answers ──").expect(&screen);
    let got = &screen[answers..];
    assert!(
        got.contains("You are pairing with another agent"),
        "{screen}"
    );
    assert!(
        got.contains("The issue it works on:\nadd a retry\n"),
        "{screen}"
    );
    assert!(got.contains("The agent stopped with:\n[s1|"), "{screen}");
    assert!(got.contains("\nthe-navigator\n"), "{screen}");
    assert!(!screen.contains("the-driver"), "{screen}");
}

/// `DONE` from the second agent ends the exchange without asking, `#decide`
/// asks it again, and `#pair off` stops the pairing.
#[test]
fn pair_stops_when_the_second_agent_has_nothing_more_to_say() {
    let screen = pairing(
        ", \"--says\", \"DONE\"",
        &[
            "#decide",
            "#pair nav",
            "fix it",
            "#decide",
            "#pair off",
            "#pair",
        ],
    );

    assert!(
        screen.contains("not pairing: #pair <agent> starts it"),
        "{screen}"
    );
    assert_eq!(
        screen.matches("nav has nothing more to say.").count(),
        2,
        "{screen}"
    );
    assert!(!screen.contains("Send this to fake?"), "{screen}");
    assert!(
        screen.contains("Pairing with nav ended: #pair off."),
        "{screen}"
    );
    assert!(
        screen.contains("Not pairing. #pair <agent> starts it."),
        "{screen}"
    );
}

/// Another conversation ends the pairing, and stops the second agent at
/// once: it knew the issue of the one it left. Its process is counted by
/// the marker it was started with, which only this run of the test uses
/// (`[x]` keeps `pgrep` from finding its own shell).
#[test]
fn pair_ends_with_the_conversation() {
    let marker = format!("pair-ends-{}", std::process::id());
    let count = format!("!pgrep -fc {marker}-[x]");
    let screen = pairing(
        &format!(", \"--says\", \"{marker}-x\""),
        &["#pair nav", &count, "#new", &count],
    );

    let ended = screen
        .find("Pairing with nav ended: the conversation is another one.")
        .expect(&screen);
    let new = screen.find("Started a new conversation.").expect(&screen);
    assert!(ended < new, "{screen}");
    assert!(screen[..ended].contains("\n1\n"), "{screen}");
    assert!(screen[new..].contains("\n0\n"), "{screen}");
}

/// Only Enter typed after the answer is shown sends it: what was left from
/// a paste at the question before does not approve the next answer.
#[test]
fn pair_does_not_send_on_input_typed_before_the_question() {
    let screen = pairing(
        ", \"--says\", \"Go with A.\"",
        &["#pair nav", "A or B?", "paste:why A?\\n\\n", "n"],
    );

    assert_eq!(
        screen.matches("Send this to fake? [Y/n]").count(),
        2,
        "{screen}"
    );
    assert!(!screen.contains("] Go with A."), "{screen}");
    assert!(
        screen.contains("Not sent: your next message goes to fake."),
        "{screen}"
    );
}

/// `#decide` before the issue does not brief the second agent without it:
/// the next message is still the issue.
#[test]
fn pair_waits_for_the_issue_before_the_second_agent_answers() {
    let screen = pairing(
        "",
        &[
            "earlier work",
            "#pair nav",
            "#decide",
            "the actual issue",
            "n",
        ],
    );

    assert!(
        screen.contains("nav has no issue yet: your next message is the issue"),
        "{screen}"
    );
    let answers = screen.find("── nav answers ──").expect(&screen);
    assert!(
        screen[answers..].contains("The issue it works on:\nthe actual issue\n"),
        "{screen}"
    );
}

/// `#pair <agent> <text>` asks the second agent something of its own, for
/// an agent already at work: the agent is not sent it, the second agent
/// starts at once with what the agent answered last, and the next message
/// is not taken as the issue.
#[test]
fn pair_with_a_text_asks_the_second_agent_alone_and_starts_at_once() {
    // This second agent answers what it got.
    let screen = pairing(
        "",
        &["A or B?", "#pair nav only review it", "n", "go on", "n"],
    );

    let started = at(
        &screen,
        "Only nav got what you wrote: fake was not sent it.",
        0,
    );
    // At once, with what was asked and the answer from before the pairing.
    let answers = at(&screen, "── nav answers ──", started);
    let asked = at(&screen, "What I ask of you:\nonly review it\n", answers);
    let answer = at(&screen, "The agent stopped with:\n[s1|", asked);
    at(&screen, "] A or B?", answer);
    let kept = at(&screen, "Not sent: your next message goes to fake.", answer);
    // The next message is the agent's, and its answer goes to the second one.
    let worked = at(&screen, "] go on", kept);
    let again = at(&screen, "── nav answers ──", worked);
    assert!(!screen[again..].contains("What I ask of you:"), "{screen}");
    assert!(!screen.contains("The issue it works on:"), "{screen}");
    assert_eq!(screen.matches("] only review it").count(), 0, "{screen}");
}

/// The work may be older than the conversation, as after `#resume agent`:
/// with a text the second agent starts before the agent answered, what it
/// writes goes to the agent after Enter, and the agent's answer goes back.
#[test]
fn pair_with_a_text_starts_before_the_agent_answered() {
    let screen = pairing("", &["#pair nav review the pairing", "", "n"]);

    let answers = at(&screen, "── nav answers ──", 0);
    let asked = at(&screen, "What I ask of you:\nreview the pairing\n", answers);
    let nothing = at(
        &screen,
        "The agent has not said anything yet: look at the work as it is.",
        asked,
    );
    let gate = at(&screen, "Send this to fake? [Y/n]", nothing);
    assert!(
        !screen[answers..gate].contains("The agent stopped with:"),
        "{screen}"
    );
    let again = at(&screen, "── nav answers ──", gate);
    at(&screen, "The agent stopped with:", again);
}

/// `#decide` asks the second agent again, also when the agent has still
/// not answered.
#[test]
fn decide_asks_the_second_agent_again_without_an_answer() {
    let screen = pairing("", &["#pair nav look at it", "n", "#decide", "n"]);

    assert_eq!(screen.matches("── nav answers ──").count(), 2, "{screen}");
}

/// The prompt names the second agent while pairing, and only then.
#[test]
fn the_prompt_shows_the_second_agent_while_pairing() {
    let screen = pairing("", &["#pair nav", "#pair off", "#agent"]);

    let on = screen.find("[fake ⇄ nav] ").expect(&screen);
    let off = screen
        .find("Pairing with nav ended: #pair off.")
        .expect(&screen);
    assert!(on < off, "{screen}");
    assert!(!screen[off..].contains("⇄"), "{screen}");
    assert!(screen[off..].contains("[fake] "), "{screen}");
}

/// What was typed before a permission request is shown does not answer it:
/// an `Allow` typed ahead, or meant for an earlier question, would let the
/// agent do what you never saw.
#[test]
fn a_permission_is_not_answered_by_what_was_typed_before_it() {
    // `1` is typed during the nap, before the agent asks.
    let screen = with_fake_agent("", &["nap 2 perm", "1", "2"]);

    assert!(screen.contains("chose:reject-once"), "{screen}");
    assert!(!screen.contains("chose:allow-once"), "{screen}");
}
