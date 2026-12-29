<p align="center">
  <img src="assets/icons/macos/AppIcon.png" width="104" alt="">
</p>

<h1 align="center">Codex Switch</h1>

<p align="center">
  Switch Codex accounts and keep your local projects and history.<br>
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>

Codex Switch is a desktop app for people who use more than one Codex account on the same Mac. Give each account a label, check its usage, and switch from the menu bar without opening the manager window.

**Development preview.** Switching back and forth with two real accounts still needs verification. The app interface is in Simplified Chinese.

| Platform | Current status |
| --- | --- |
| macOS · Apple Silicon | Account sign-in, switching, and usage tracking are implemented. |
| Windows · x64 | The window and tray are implemented. Sign-in, switching, and usage tracking are unavailable. |

## What you can do on a Mac

- **Find the right account.** Search by email, nickname, or a label you choose. The app checks both the user and workspace when saving a login.
- **Check usage before switching.** See the 5-hour and 7-day usage windows and reset times when available. Refresh an account directly from its row.
- **Switch from the menu bar.** Choose a recent account or use the full account list. When ChatGPT is running, Codex Switch requests a normal quit before opening the selected profile.

## Before you switch

> [!IMPORTANT]
> All accounts share `~/.codex`. Switching changes the active login for the desktop app **and any CLI using that directory**. Local history, projects, settings, and any secrets in that directory may be available to the next account.

ChatGPT desktop profiles have separate data directories. Codex Switch does not merge regular ChatGPT chats. Continuing a Codex conversation can send its context through the newly selected account. Use separate operating system users if your accounts need strict isolation.

Save your work, wait for tasks to finish, and close other Codex CLI processes using the shared directory. The manager cannot detect every running task. It will stop the switch if ChatGPT refuses to quit or times out.

## Try it from source

On an Apple Silicon Mac, install the Xcode Command Line Tools and Rust. The project uses Rust 1.97.1 in CI. From the repository root, try the interface with three sample accounts in a temporary directory.

```sh
cargo run --locked -- --preview
```

Quit the preview from the menu bar using **退出 Codex Switch**. To use real accounts, install the official client at `/Applications/ChatGPT.app` and run the following command.

```sh
cargo run --locked
```

1. Select **新增账号** (Add account) and complete Codex sign-in in your browser.
2. Use **… → 编辑备注** (Edit label) to give the account a name you recognize.
3. Select **切换** (Switch) or choose the account in the menu bar. Check the active identity in the official app before continuing work.

## Where your login goes

Codex Switch supports a single file-based ChatGPT login per Codex home. It moves the active `auth.json` between `~/.codex` and account directories under `~/.codex-switch`. It does not parse the token contents. The manager stores account details and labels in a local SQLite database without application-level encryption.

Removing an account from the list leaves its login and profile files on disk. Quitting or uninstalling the manager does not restore the previous login. Switch back to the account you want to keep active before uninstalling.

[Contributing](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [MIT license](LICENSE)
