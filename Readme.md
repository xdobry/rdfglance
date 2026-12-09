# RDFGlance

**RDFGlance** is an open-source application designed to provide a visual representation of RDF (Resource Description Framework) data. The application is programmed using `Rust`, ensuring high performance and safety.

- See the structure of your RDF data — even millions of triples — at one glance
- Explore RDF Data, use advanced graph algorithm and visualization in seconds without coding.
- Easy to install (Small Desktop App - self-contained executable is only some MB)
- Optionally [Serverless WASM Based Web Application](https://xdobry.github.io/rdfglance/) (limited functionality)
- Zero runtime needed
- No HTML, No Server, 100% React free
- No tracking, No account needed, real open source
- Engineered for real users by a real programmer, written in Rust for direct, uncompromised performance on the metal.
- Multithread Processing to use 100% of your CPU power
- AI Ready with MCP Protcol (Use rdfglance from AI Chat)

Try [Rdfglance WASM version](https://xdobry.github.io/rdfglance/) directly in your browser.
You can browse your RDF Data online.
The WASM version does not offer all functionality. Especially no multithread non-blocking processing.

You may pass query parameter with url of ttl data to be loaded.
https://xdobry.github.io/rdfglance/?url=https://purl.humanatlas.io/asct-b/kidney

The server with ttl data should allow cors by setting the http header "access-control-allow-origin: *" in the response.

## Description

**RDFGlance** allows users to easily visualize and interact with `RDF` data. 
It is `RDF` Visualization tool.
It provides a user-friendly interface to explore the relationships and properties within `RDF` datasets in different ways: as visual interactive graph, table or data sheet.
The application is suitable for developers, researchers, publisher and anyone interested in working with semantic web technologies.

My primary goal was to ensure the program runs as fast as possible and maintains high performance even when handling large datasets.
Therefore, the program has been optimized to efficiently process and manage large number of triples and records.

![screenshot](documentation/screeshots/rdf-glance_anim.gif)

Individually styled visualization of nodes and edges

![screenshot](documentation/screeshots/milenium_falcon_pilot_movies.png)

Orthogonal edge routing

![screenshot](documentation/screeshots/orth-routing.png)

Visual Query Builder

![screenshot](documentation/screeshots/visual-query.png)


[Manual](documentation/manual.md)

## AI-assisted exploration with MCP

RDFGlance is AI-ready: through the Model Context Protocol (MCP), compatible AI
assistants can inspect the dataset open in the desktop app, explore typed
instances, and look up nodes from natural-language requests. RDFGlance provides
the data and visual views; the assistant helps you navigate them.

See the [MCP guide](documentation/mcp.md) for setup instructions and an overview
of what you can do. The [MCP API reference](documentation/mcp_api.md) documents
the available tools, parameters, and examples.

### Automated Copilot chat tests

The scripted chat runner uses the Copilot SDK and the desktop MCP server:

```powershell
python -m pip install -r tests/requirements-chat-test.txt
cargo build --package rdf-glance-desktop-mcp
python tests/chat-test.py
```

By default it runs `tests/chat-test-programming.yaml` and writes an HTML report
to `target/chat-test-report/index.html`. Use `--config`, `--dataset`,
`--executable`, `--model`, or `--report` to override those defaults, and
`--validate-only` to check a YAML file without starting Copilot. Copilot CLI
authentication must already be configured for the account running the test.

## Features

RDFGlance offers the following visualization capabilities for RDF data:

- Visual interactive graph
- data tables organized by instance types.
- You can navigate the nodes like in browser from node to node.
- Display of statistical information about types, data properties, and references, sorted by type
- Can safe all data, graph and styles as project in own binary format for fast loading.
- Compute some graph statistics and adapt node size of their result. Following graph statistics are implemented:
  - betweenness centrality
  - closeness centrality
  - degree centrality
  - page rank
  - k-core centrality
  - eigenvector centrality
  - louvain clustering (community detection) - used to color nodes
  - spectral clustering
- Layout Graphs Types
  - force directed default
  - circular
  - hierarchical
  - spectral
  - linear
  - orthogonal edge routing
- Visual Query Editor, join class relations to one table view, filtering and sorting
- CSV Export for table views
- SVG Export of visual graph
- Semantic zoom based on graph statistics
- Can open ttl file passed as start parameter
- Can open ttl file dropped from explorer
- Support for display of multilingual data

The RDF Data can be loaded by using following formats:

- ttl
- rdf/xml - need rdf file extension
- trig - named graphs are ignored
- nt (n-tuples)
- nq (n-quads) - named graphs are ignored
- jsonld - rdf encoded as jsonld

Also some non RDF Data can be imported and internally converted to RDF

- json - All JSON Objects will be RDF Node. Object properties are created from JSON tree structure
- xml - All complex XML tags (not only text content) will be RDF nodes. Object properties are created from XML tree structure
- csv - One row will be one RDF node. Columns will be data properties.

After importing non-RDF data you may use reference resolver (see file menu) to create object properties from primary and foreign key data properties.

Defined prefixes are taken from the input file if possible.

The program assumes that the RDF nodes (triples) are organized using RDFS (RDF Schema).
So every node have a assigned rdf type. The program index and show all data using these types.

Some features of RDF are not supported very well. This includes:

- named graphs not supported
- RDF list (you may resolve the lists to simple predicates. The order are preserved)
- RDF-star (RDF*) not supported

I hope to improve it in later versions but some of them (named graphs and RDF*) whould need almost whole rework of the system.
You may use github issue system to report bug and feature wishes.

## Installation

The application is only one executable file without dependencies that can be just copied somewhere.
So no installation package need to be provided.
As windows user you can just use executable from releases directory:
[github releases](https://github.com/xdobry/rdfglance/releases)

You may also associate the TTL file extension with the program.
So you can open rdf-glance just by double-click on the file in the file explorer.

## Compilation

To compile **RDFGlance**, you need to have [Rust installed](https://www.rust-lang.org/tools/install) on your system.
Follow these steps to compile the application:

1. Clone the repository:
  ```sh
  git clone https://github.com/xdobry/rdfglance.git
  cd rdfglance
  ```

2. Build the application using Cargo:
  ```sh
  cargo build --workspace --release
  ```

3. The compiled binary will be located in the `target/release` directory.

You may also pick the precompiled executable for windows from [github releases](https://github.com/xdobry/rdfglance/releases).

The Rust code is organized as a Cargo workspace:

- `crates/rdf-core` contains the RDF model and shared indexing primitives.
- `crates/rdf-analytics` contains graph statistics and clustering algorithms.
- `crates/ui` contains the application and its graph visualization/layout.
- `crates/ui-desktop` and `crates/ui-wasm` provide the desktop and browser entry points.

To check or test the workspace, run `cargo check --workspace` or `cargo test --workspace` from the repository root.

## Usage

After compiling the application, you can run it using the following command:
```sh
cargo run --package rdf-glance-desktop --release
```

The desktop application emits `info` and higher-level tracing events to stderr by default. Set `RUST_LOG` to control verbosity, for example `RUST_LOG=warn` to suppress informational events or `RUST_LOG=trace` to include trace events. Orthogonal-routing diagnostics additionally require building with `--features rdf-glance/debug-orth`. The WASM application does not install a logging subscriber, so tracing output is suppressed in the browser by default.

Use `$env:RUST_LOG = "off"` in powershell on windows to disable logging

For more information on how to use **RDFGlance**, refer to the documentation provided in the [repository](documentation/manual.md).

## Wasm Web Application Build

You can run the application in browser using the WASM (Web Assembly) technology.
The rust code is compiled to wasm that can be run in browser in almost native code speed.
The HTML engine is not used and the application render the UI using WebGL.

Prepare wasm compilation

  ```sh
  rustup target add wasm32-unknown-unknown
  cargo install trunk
  ```

  ```sh
  cargo build -p rdf-glance-wasm --target wasm32-unknown-unknown
  ```

Run the browser client from its crate directory:

  ```sh
  cd crates/ui-wasm
  trunk serve
  ```

You can run the application in your browser using local address : http://localhost:8080

Build static web content. Output in dist folder

  ```sh
  trunk build
  ```

Build for github pages

  ```sh
  trunk build --release --public-url /rdfglance/
  ```


The last web release is available here [Rdfglance WASM version](https://xdobry.github.io/rdfglance/)

You need to configure vs code to switch to wasm mode by Ctrl-Shift-P + Preferences Open User Settings (JSON). Add option

     "rust-analyzer.cargo.target": "wasm32-unknown-unknown",


## Known Problems

- Some RDF files can not be read. You will see the error messages in the std output. It seems that the used oxrdf parser is quite sensitive.
- For WASM (Web) the loading big rdf files the gui may freeze for a while. Multithread processing is not support for WASM
- There is configurable limit of visual nodes in visual graph set to 40.000. It depends on your computer and data how hight the limit can be set for acceptable performance.
- If your computer has no GPU support the application can be quite slow, especially in browser.

I hope that the application can be useful for others. 
Please report your feature request as [github issue](https://github.com/xdobry/rdfglance/issues).

## Technology

**RDFGlance** leverages the `egui` library, a simple and fast GUI library for Rust that can create both desktop and web applications using WebAssembly (Wasm).
Unlike traditional web applications that rely on HTML and React, `egui` allows for a more lightweight and efficient approach. This results in a smaller application size and improved performance, enabling **RDFGlance** to handle and display larger RDF datasets, up to 100,000 triples, without any delays.

**RDFGlance** uses some `oxigraph` rust libraries. 

I have developed the application because my frustration about low performance of existing rdf solutions and I wanted to learn and test Rust and `egui` framework.
It is a learning and hobby project.

## Releases

You can use ready to use binaries for windows see [github releases](https://github.com/xdobry/rdfglance/releases) 

## Contributing

I welcome contributions from the community.
If you find something odd, please open an issue — even small notes help.
Please report bugs only this way they can be fixed.
You can also create [github issue](https://github.com/xdobry/rdfglance/issues) or just drop me an email <mail@xdobry.de>.

I've been developing open-source software for many years, but lately I hardly get any feedback, even though it's being used.

## License

**RDFGlance** is licensed under the GPL License. See the `LICENSE` file for more details.