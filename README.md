# pastry

- `cat thing | pastry` prints a link to a paste.
- Paste code, markdown, images, videos, PDFs, or anything else. Several files in one paste get one tab each. A directory gets a file tree.
- Code gets syntax highlighting and language detection. Markdown is rendered, including [Mermaid](https://mermaid.js.org) diagrams.
- Pastes are private by default. A private paste is encrypted, and its link holds the only key.
- Only you can upload. Each machine logs in once with `pastry login`, which you approve in your browser.
- `pastry --public` gives a paste a short number like `P12` and lists it on the front page.

## Usage

Paste standard input:

```
cat build.log | pastry
```

Paste files. Each file gets a tab, and file names pick the highlighting:

```
pastry main.rs README.md screenshot.png
```

Paste a directory. The page shows its files as a tree. Hidden files and files that `.gitignore` excludes are left out:

```
pastry src/
```

Name standard input, set a title, or pick the language yourself:

```
kubectl get pods -o yaml | pastry --name pods.yaml --title 'pods before the fix'
pbpaste | pastry --lang rust
```

Make a public, numbered paste:

```
pastry --public notes.md
```

A link shared in Slack, Discord, or similar apps unfurls into a preview. The preview shows the title, the file name, and a picture of the first lines of code, the image itself, or a frame of the video. The app's servers fetch the link to make it, even for a private paste. To show only the site's name, hide the preview:

```
pastry --no-preview secrets.env
```

Every paste view has `raw` and `download` links. `raw` links work with `curl`.

The website at the server's address takes uploads too, once you unlock it with the master token. Type or paste text and attach files.

## Setup

Install `pastry` with [Nix](https://nixos.org):

```
nix profile install github:landaire/pastry
```

Then log in once on each machine:

```
pastry login --server https://paste.landaire.net
```

It prints a link and a code. Open the link, unlock the browser with the master token, type the code, and approve. The machine gets its own token, saved in `~/.config/pastry/config.toml` along with the server address.

The code is typed rather than carried in the link. Someone who sends you a link to approve their own login therefore gets nothing, unless they also get you to type their code.

The master token is in `secrets/pastry-master-token.age` in the `apps` server repository. Decrypt it with your SSH key using [age](https://age-encryption.org):

```
age -d -i ~/.ssh/id_ed25519 ~/dev/apps/secrets/pastry-master-token.age
```

The master token only unlocks browsers. An unlocked browser shows the upload form and the list of your devices, where you can revoke any of them. A browser stays unlocked for 30 days, or until you click "lock this browser".

## How private pastes are protected

The server makes a random secret for each private paste and puts it in the paste's link. It derives the encryption keys from that secret and never stores it. File contents, file names, titles, and languages are all encrypted. If someone copies the storage bucket or the database, they cannot read private pastes without the links.

The server sees a paste while it is uploaded and while someone views it. A server that is compromised while running can read pastes that pass through it during that time.

Public pastes are not encrypted.

## Building and hosting

See [DEVELOPING.md](DEVELOPING.md) for building with [Buck2](https://buck2.build), running a local server, and deploying to NixOS.
