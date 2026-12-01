# zledsh - The Unix shell for the agentic age

ZLEDSH is a modern Unix shell written in Rust for macOS and Linux, targeting POSIX.1-2024 (Issue 8) and combining traditional shell scripting with advanced interactive features and on-demand AI assistance.

## What it can do

First and foremost, it is a normal, everyday shell, much like Bash or Zsh. However, you can connect it to an LLM to get help interpreting previous output or crafting commands that would otherwise require some thought or a trip to the documentation.

Here are a couple of examples using the `??` prefix, which directly executes the suggested command:

```shell
$ ?? how many Rust files are in src/?
$ find src -type f -name '*.rs' | wc -l
      63
```

```shell
$ ?? What is the weather in Berlin?
$ curl -s 'https://wttr.in/Berlin?format=3'
Berlin: 🌤️  +-0°C
```

```shell
$ ?? Write a HelloWorld shell script to hello.sh and execute it
$ printf '#!/bin/sh\nprintf "Hello, World!\\n"\n' > hello.sh && chmod +x hello.sh && ./hello.sh
Hello, World!
```

Don't fully trust your model and want to review the command before executing it? Use `?` to prefill the shell prompt, leaving the command editable until you press Enter:

```shell
$ ? convert image.png to jpg and ensure that the filesize is below 100kb
$ magick image.png -strip -define jpeg:extent=100KB image.jpg && test "$(wc -c < image.jpg)" -lt 100000 && ls -lh image.jpg || { rm -f image.jpg; echo 'Could not produce a JPG below 100 KB with JPEG extent constraint' >&2; exit 1; }
-rw-r--r--@ 1 kwood  staff    92K Dec  1 09:38 image.jpg
```

## What else?

ZLEDSH can also act as a filter, allowing you to pipe text through an LLM.

```shell
$ echo "1 2 3" | zledsh --filter "reverse the list and add 3 to every number"
6 5 4
```

## I'm sold. How do I install and try it?

```sh
cargo install --locked --path .
```

[Install and get started](docs/getting-started.md) · [Documentation](docs/README.md)

## License

[MIT](LICENSE).
