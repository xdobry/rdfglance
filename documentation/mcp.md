# RDFGlance and MCP

## What is MCP?

The [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) lets AI
assistants connect to external tools and data. RDFGlance's MCP server connects
an assistant to the dataset open in the RDFGlance desktop app, so you can ask
questions in natural language and explore the results in RDFGlance.

## Why use RDFGlance through MCP?

A regular chat can discuss RDF data, but it does not provide RDFGlance's live,
interactive interface for exploring complex graphs. With MCP, an assistant can
inspect your data and help create useful visualizations that you can explore
directly in the app. Load a dataset once, then switch between tables, node
details, visual queries, and interactive graphs.

The main advantage is quick, hands-on visualization, not the analytics engine.
Graph analysis is an additional capability. RDFGlance also includes a tailored
agent skill at [`.github/skills/rdfglance/SKILL.md`](../.github/skills/rdfglance/SKILL.md)
that helps the assistant ask useful follow-up questions when your analytical
goal is still open.

Automatic skill discovery through MCP depends on future protocol and client
support. Until a client supports and enables it, install the skill separately
in the consuming project, for example at `.github/skills/rdfglance/`. Include
both `SKILL.md` and its `references/` directory so the examples are available
without access to the RDFGlance source repository.

### Sessions and shared state

Each running RDFGlance MCP instance uses one shared dataset and UI state. MCP
sessions are client-server connections, not isolated chat workspaces; connected
sessions can therefore change the same views and working graph. For predictable
interactive use, connect one active chat at a time to each RDFGlance instance.

## What can you do with MCP?

- **Understand a dataset:** Ask what it contains, which types and properties are
  present, and how its entities are connected. Search for values or inspect an
  individual node and its relationships.
- **Explore records:** Open instances in a table, filter and sort them by their
  properties or relationship counts, and browse the matching nodes.
- **Build visualizations:** Create interactive graphs, expand them through
  relationships, and arrange the results with graph layouts. Visual Queries can
  follow relationships across types and summarize results in tables.
- **Run graph analysis:** Calculate measures such as PageRank or identify
  clusters with Louvain or spectral clustering, then inspect the results in the
  graph and statistics views.
- **Export and share results:** Export table results as CSV, graph nodes and
  edges as CSV, or a graph view as SVG. You can also capture the current view as
  an image.
- **Explore open-ended questions:** Ask the assistant to help clarify what to
  investigate next; the RDFGlance skill supports follow-up questions and
  iterative exploration.

For exact tool names, parameters, and examples, see the [MCP API reference](mcp_api.md).

## Build and configure with Claude Code

Build the MCP executable from the repository root:

```powershell
cargo build --package rdf-glance-desktop-mcp --release
```

Create a project-level `.mcp.json` in the folder where you run Claude Code.
Replace the example paths with the actual locations on your computer:

```json
{
  "mcpServers": {
    "rdfglance": {
      "type": "stdio",
      "command": "C:\\path\\to\\rdfglance\\target\\release\\rdf-glance-mcp.exe",
      "args": [
        "C:\\path\\to\\rdfglance\\sample-rdf-data\\programming_languages.ttl"
      ]
    }
  }
}
```

The file argument is optional. When provided, RDFGlance opens that dataset
when the client starts the server; otherwise, use the dataset already open in
RDFGlance. Claude Code may ask you to approve a project-level MCP server
before connecting. See the [Claude Code MCP guide](https://docs.anthropic.com/en/docs/claude-code/mcp)
for details.

## Configure in VS Code

VS Code uses `.vscode/mcp.json` and a `servers` property rather than the
`.mcp.json` / `mcpServers` format above. Use this equivalent configuration,
again replacing the example paths:

```json
{
  "servers": {
    "rdfglance": {
      "type": "stdio",
      "command": "C:\\path\\to\\rdfglance\\target\\release\\rdf-glance-mcp.exe",
      "args": [
        "C:\\path\\to\\rdfglance\\sample-rdf-data\\programming_languages.ttl"
      ]
    }
  }
}
```

See the [VS Code MCP documentation](https://code.visualstudio.com/docs/copilot/chat/mcp-servers)
for connecting to MCP servers and configuring other clients.

## Example conversation

With a dataset loaded, you could ask:

> **User:** What kinds of things are in this dataset?
>
> **Assistant:** I’ll check the dataset and summarize its types and counts.
>
> **User:** Show me some programming languages and how they are connected.
>
> **Assistant:** I’ll open the matching instances and create a graph you can
> explore in RDFGlance.

The assistant should use type IRIs from the dataset rather than guessing
identifiers from display labels. It can also filter results or inspect a
particular node when asked.

## Other launch options

The MCP server uses stdio by default. You can also run it directly:

```powershell
.\target\release\rdf-glance-mcp.exe
```

To use Streamable HTTP instead:

```powershell
.\target\release\rdf-glance-mcp.exe --transport streamable-http --host 127.0.0.1 --port 8080
```

The HTTP endpoint is `/mcp` and has no authentication. Bind to `127.0.0.1`
unless other machines are meant to access it; binding to `0.0.0.0` exposes it
on all network interfaces.

To test the stdio transport with the MCP Inspector (with a debug build):

```powershell
npx @modelcontextprotocol/inspector .\target\debug\rdf-glance-mcp.exe
```