# Testin MPC

- build the app `cargo build --package rdf-glance-desktop-mcp`

`python tests\mcp-test.py`

# Testing MCP with AI Agent

You need copilot that is loged in. Also python copilot sdk installed

`$env:COPILOT_CLI_PATH="......."`

or also pass COPILOT_GITHUB_TOKEN if build in auth does not work (obtain the token from github setting you need
'Copilot Request' right)

`set COPILOT_GITHUB_TOKEN=.....`

You need also build the app first
Run test

`python tests\chat-test.py --config tests\chat-test-starwars.yaml --report target\chat-starwars-report\index.html`

