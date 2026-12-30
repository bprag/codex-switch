<p align="center">
  <img src="assets/icons/macos/AppIcon.png" width="96" alt="">
</p>

<h1 align="center">Codex Switch</h1>

<p align="center">
  Switch Codex accounts from the Mac menu bar or Windows system tray and keep your local projects and history.
</p>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a><br>
  <a href="#quick-start">Quick start</a> ·
  <a href="#switch-accounts">Switch accounts</a> ·
  <a href="#local-data">Local data</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![Codex Switch preview showing sample accounts side by side with plans, usage, remaining allowances, and reset countdowns](assets/readme/accounts.png)

Use Codex for both personal and work projects? Check how much quota each account has left without switching logins. When you switch, your Codex history stays on this computer and each account keeps its own ChatGPT desktop data.

- **Find an account.** Give accounts labels like “Personal” and “Work” and search by email, nickname, or label.
- **Compare usage.** Check 5-hour and 7-day usage and refresh individual cards. Pro cards show only the 7-day window. A countdown appears when the service provides a reset time.
- **Switch from the menu bar or system tray.** Right-click the icon to find **新增账号** (Add account) at the top. Up to eight recent accounts appear below it, with the current account first. Left-click to show or hide the main window.

## Quick start

**Development preview.** The interface is in Simplified Chinese.

| Platform | Current support |
| --- | --- |
| macOS · Apple Silicon | Sign-in, menu bar switching, and usage tracking |
| Windows · x64 | Sign-in, tray switching, and usage tracking implemented. [Native validation](docs/windows.md) is pending. |

### Run the Windows x64 ZIP

Choose a [release](https://github.com/bprag/codex-switch/releases) with a `Codex-Switch-<version>-x64.zip` asset. Extract the ZIP to a permanent folder and open `codex-switch.exe`. To add a desktop shortcut, right-click the extracted EXE and create a shortcut. Real accounts still require the Microsoft Store version of Codex for the same Windows user.

**Press Ctrl+Q before updating.** Replace the previous ZIP build’s EXE in place. If you're moving from the MSI, extract to a new folder and point your shortcuts to the new EXE. Both builds share local data. Uninstalling the old MSI deletes that data, so keep the MSI installed to retain your accounts.

### Try sample accounts from source

Install Rust (CI uses 1.97.1) and the Xcode Command Line Tools on macOS or MSVC C++ Build Tools and the Windows SDK on Windows x64. Run this command from the repository root.

```sh
cargo run --locked -- --preview
```

Preview mode creates 1,000 sample accounts in a temporary directory and simulates usage. Real sign-in and switching are disabled.

Search for `luna001`, choose **… → 编辑备注** (Edit label), enter `Personal`, and click **保存** (Save). Search for `Personal` to find the same card. Press **⌘Q** (**Ctrl+Q** on Windows) to quit the preview before starting the app in normal mode. Only one instance can run at a time.

### Add your accounts

On macOS, install the official client at `/Applications/ChatGPT.app`. On Windows, install Codex from the Microsoft Store (`OpenAI.Codex`). Only the native Windows profile is supported. WSL profiles are outside the current scope. Codex Switch uses the desktop client’s bundled Codex CLI and supports one file-based ChatGPT login per Codex home.

Open the extracted EXE on Windows. To run from source, use the following command from the repository root.

```sh
cargo run --locked
```

On first launch, Codex Switch verifies and imports your active Codex account in the background. You can keep using Codex without signing in again. If you’re signed out or verification fails, the list stays empty and the app retries on the next normal launch. Automatic import stops once you have saved accounts or have manually removed an account. A fresh install after a full uninstall checks again.

To add another account, right-click the menu bar or tray icon, choose **新增账号** (Add account), and sign in through your browser. You can also click **＋** in the main window or press **⌘N** (**Ctrl+N** on Windows). A card appears once the app verifies the user and workspace. **Adding an account leaves your current login active.**

## Switch accounts

> [!IMPORTANT]
> All accounts share `~/.codex` (`%USERPROFILE%\.codex` on Windows). Switching changes the active login for **both the desktop app and any Codex CLI using that directory**. The next account may have access to local projects, history, settings, and secrets in that directory.
>
> Continuing a Codex conversation may send its context through the new account. Use separate OS users if you need strict isolation.

1. **Save your work and wait for tasks to finish.** Close other Codex CLI processes using the same directory. The manager cannot detect every running task.
2. Right-click the menu bar or tray icon and select the account. If it isn't listed, choose **打开主窗口** (Open main window), search for the account, and click the two arrows on its card.
3. If ChatGPT is running, the manager asks it to quit normally before opening the selected profile. **Confirm the account and workspace** in the official client before resuming work.

## Local data

| Data | Where it lives |
| --- | --- |
| Codex projects, history, and settings | All accounts share `~/.codex`. |
| Login files | When you switch, the manager moves `auth.json` between `~/.codex` and account directories under `~/.codex-switch` without parsing the tokens. |
| ChatGPT desktop data | Each account uses a separate data directory. Regular ChatGPT chats stay separate. |
| Account details and labels | The manager stores them in a local SQLite database under `~/Library/Application Support/CodexSwitch/` on macOS or `%LOCALAPPDATA%\CodexSwitch` on Windows without application-level encryption. |

## FAQ

<details>
<summary>Where can I check why a menu bar or tray switch failed?</summary>

Right-click the menu bar or tray icon and choose **打开主窗口** (Open main window) to see any errors. If ChatGPT refuses to quit or times out, the manager stops the switch. **停止等待** (Stop waiting) cannot undo a quit or launch request already sent. Check the active account in the official client before continuing.

</details>

<details>
<summary>Why is the manager still running after I close the window?</summary>

When the menu bar or tray icon is available, closing the window hides the manager. Right-click the icon and choose **退出** (Quit) or press **⌘Q** (**Ctrl+Q** on Windows) in the main window to exit.

</details>

<details>
<summary>Does removing an account sign me out?</summary>

No. Choosing **… → 移除账号** (Remove account) deletes the local account record and credential references and clears the manager’s database backup. Login files, profile directories, and sessions remain on disk.

</details>

<details>
<summary>How do I uninstall? Does quitting or uninstalling restore my previous account?</summary>

Neither action restores your previous account. Before clearing data, switch to the account you want to keep active, then quit the official desktop client. **Clearing data preserves the current Codex login, projects, and history. You’ll need to sign in again for other accounts.**

- **macOS** Choose **卸载 Codex Switch…** (Uninstall Codex Switch) from the application menu. Click **卸载并清除数据** to delete the data and move the app to the Trash.
- **Windows ZIP** Press **Ctrl+Q** and delete the extracted EXE and its shortcuts to keep your data. To erase local data as well, first right-click the tray icon and choose **清除本地数据… → 清除数据并退出** (Clear data and quit), then delete the EXE.

Confirming data removal permanently deletes the manager’s account list, labels, settings, backups, and credentials. This also removes parked logins and private desktop profiles under `.codex-switch` in your home directory, including profiles for accounts you previously removed. Restoring the app won’t recover this data.

</details>

## Contributing

[Contributing guide (Chinese)](CONTRIBUTING.md) · [Architecture (Chinese)](docs/architecture.md) · [Report a bug](https://github.com/bprag/codex-switch/issues/new?template=bug.md) · [MIT license](LICENSE)

Please include steps to reproduce with sample accounts. Omit real login files, databases, and conversation content.
