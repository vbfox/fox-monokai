# Fox Monokai Theme

A [Monokai][monokaipro] theme, inspired by the [One Monokai Theme][onemonokai] for Visual Studio Code.

[monokaipro]: https://monokai.pro/
[onemonokai]: https://github.com/azemoh/vscode-one-monokai

## Supported applications

- Windows Terminal
- Ghostty
- [Zed](fox-monokai-zed/README.md)

## Checkout

This repository uses submodules. To clone it, use the following command:

```bash
git clone --recurse-submodules
```

## Windows Terminal

1. Open Windows Terminal.
2. Open the settings (Ctrl + ,).
3. In the settings file, add the JSON structure to the "schemes" array from [WindowsTerminal.json](WindowsTerminal.json)

## Ghostty

The file [ghostty](ghostty) is a theme file for [Ghostty](https://ghostty.org/). To install it, create a symbolic link to the file in the Ghostty themes directory:

```sh
#MacOS
mkdir -p ~/.config/ghostty/themes
ln ghostty ~/.config/ghostty/themes/FoxMonokai
```
