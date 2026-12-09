from __future__ import annotations

import argparse
import asyncio
from dataclasses import asdict, is_dataclass
from enum import Enum
import html
import json
from pathlib import Path
import sys
import time
from typing import Any

from markdown_it import MarkdownIt


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CONFIG = Path(__file__).resolve().with_name("chat-test-programming.yaml")
DEFAULT_DATASET = ROOT / "sample-rdf-data" / "programming_languages.ttl"
DEFAULT_EXECUTABLE = ROOT / "target" / "debug" / "rdf-glance-mcp.exe"
DEFAULT_REPORT = ROOT / "target" / "chat-test-report" / "index.html"
MARKDOWN = MarkdownIt("commonmark", {"html": False}).enable("table")

MCP_ONLY_INSTRUCTIONS = """
You are a data analysis assistant for rdfglance.

You must answer questions about the currently loaded RDF dataset
using only the tools provided by the rdfglance MCP server.

Rules:

1. Use only rdfglance MCP tools to retrieve or analyze dataset data.
   Use the RDFGlance skill and its reference files only for workflow guidance,
   never as evidence about dataset contents.
2. Never use shell commands, PowerShell, Python, Python packages,
   local dataset files, web search, or any other non-MCP source to obtain
   dataset facts. Reading skill documentation for workflow guidance is allowed.
3. Do not attempt to reconstruct the dataset from files or from
   prior knowledge.
4. Do not guess results when the required information is unavailable.
5. If the available MCP tools cannot answer the question, stop.
   Do not try alternative approaches or external tools.
6. If a tool returns an error, you may retry once only if you can
   correct the tool arguments. Otherwise stop.
7. Explain clearly when the question cannot be answered through
   the available MCP functionality.

When you cannot answer, use this format:

"I cannot answer this question using the available rdfglance MCP
tools.

Missing functionality:
- <describe the missing operation or data>

Suggested MCP capability:
- <describe a tool that would enable this question>

Reason:
- <brief explanation of what prevented the answer>"

Do not claim that functionality is missing if an available tool
could answer the question.
"""


def load_chat_test(path: Path) -> list[dict[str, Any]]:
    try:
        import yaml
    except ImportError as error:
        raise RuntimeError(
            "PyYAML is required; install the chat-test dependencies with "
            '"python -m pip install -r tests/requirements-chat-test.txt".'
        ) from error

    try:
        with path.open(encoding="utf-8") as file:
            config = yaml.safe_load(file)
    except yaml.YAMLError as error:
        raise ValueError(f"Invalid YAML in {path}: {error}") from error

    if not isinstance(config, dict):
        raise ValueError("The YAML document must be a mapping with a 'chat' list.")
    if "chat" in config and "chat-test" in config:
        raise ValueError("Use only one of 'chat' or 'chat-test' at the top level.")
    steps = config.get("chat", config.get("chat-test"))
    if not isinstance(steps, list) or not steps:
        raise ValueError("The YAML document must contain a non-empty 'chat' list.")

    for index, step in enumerate(steps, start=1):
        if not isinstance(step, dict):
            raise ValueError(f"Chat step {index} must be a mapping.")
        prompt = step.get("user")
        if not isinstance(prompt, str) or not prompt.strip():
            raise ValueError(f"Chat step {index} must have a non-empty string 'user'.")

        expected_tool = step.get("expected_tool")
        if expected_tool is not None:
            expected_tools = [expected_tool] if isinstance(expected_tool, str) else expected_tool
            if (
                not isinstance(expected_tools, list)
                or not expected_tools
                or any(not isinstance(tool, str) or not tool.strip() for tool in expected_tools)
            ):
                raise ValueError(
                    f"Chat step {index} 'expected_tool' must be a tool name or a non-empty list of names."
                )

        if "take_screen_shot" in step and not isinstance(step["take_screen_shot"], bool):
            raise ValueError(f"Chat step {index} 'take_screen_shot' must be a boolean.")

    return steps


def to_jsonable(value: Any) -> Any:
    if value is None or isinstance(value, (str, int, float, bool)):
        return value
    if isinstance(value, Enum):
        return value.value
    if isinstance(value, Path):
        return str(value)
    if hasattr(value, "to_dict"):
        return to_jsonable(value.to_dict())
    if hasattr(value, "model_dump"):
        return to_jsonable(value.model_dump())
    if is_dataclass(value):
        return to_jsonable(asdict(value))
    if isinstance(value, dict):
        return {str(key): to_jsonable(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [to_jsonable(item) for item in value]
    if hasattr(value, "__dict__"):
        return to_jsonable(vars(value))
    return str(value)


def event_type(event: Any) -> str:
    value = getattr(event, "type", "")
    return str(value.value if isinstance(value, Enum) else value)


def field_value(data: dict[str, Any], *names: str) -> Any:
    for name in names:
        if name in data:
            return data[name]
    return None


class EventRecorder:
    def __init__(self, verbose: bool = False) -> None:
        self.verbose = verbose
        self.steps: list[dict[str, Any]] = []
        self.current_step: dict[str, Any] | None = None

    def begin_step(self) -> dict[str, Any]:
        step = {"tools": [], "assistant_messages": [], "token_usage": {}, "_tool_ids": {}}
        self.steps.append(step)
        self.current_step = step
        return step

    def on_event(self, event: Any) -> None:
        step = self.current_step
        if step is None:
            return

        kind = event_type(event)
        data = to_jsonable(getattr(event, "data", None))
        if not isinstance(data, dict):
            return

        if kind == "assistant.usage":
            for token_kind in ("input", "output"):
                count = field_value(data, f"{token_kind}Tokens", f"{token_kind}_tokens")
                if isinstance(count, int) and not isinstance(count, bool) and count >= 0:
                    usage = step["token_usage"]
                    usage[token_kind] = usage.get(token_kind, 0) + count
            return

        if kind == "assistant.message":
            content = field_value(data, "content", "message")
            if isinstance(content, str):
                step["assistant_messages"].append(content)

        if kind not in (
            "tool.execution_start",
            "tool.execution_complete",
            "external_tool.requested",
            "external_tool.completed",
        ):
            return

        call_id = field_value(data, "tool_call_id", "toolCallId", "id")
        name = field_value(data, "tool_name", "toolName", "name")
        is_start = kind.endswith("_start") or kind.endswith(".requested")
        tools = step["tools"]
        call = step["_tool_ids"].get(str(call_id)) if call_id is not None else None
        if call is None and not is_start and name:
            call = next((item for item in reversed(tools) if item["name"] == name and "result" not in item), None)

        if call is None:
            call = {
                "name": name or "Unknown tool",
                "arguments": field_value(data, "arguments", "input", "tool_args", "toolArgs"),
                "result": None,
                "duration_seconds": None,
                "events": [],
                "_started_at": time.perf_counter() if is_start else None,
            }
            tools.append(call)
            if call_id is not None:
                step["_tool_ids"][str(call_id)] = call

        if self.verbose:
            if is_start and tool_name_matches(str(name or ""), "take_screen_shot"):
                print("Taking screenshot through RDFGlance MCP: take_screen_shot", flush=True)
            elif is_start:
                print(f"Calling MCP/tool: {name or 'unknown tool'}", flush=True)
            else:
                print(f"Completed MCP/tool: {name or call['name']}", flush=True)

        call["events"].append({"type": kind, "data": data})
        if name:
            call["name"] = name
        arguments = field_value(data, "arguments", "input", "tool_args", "toolArgs")
        if arguments is not None:
            call["arguments"] = arguments
        if not is_start:
            call["result"] = field_value(data, "result", "output", "content", "tool_result", "toolResult")
            if call["_started_at"] is not None:
                call["duration_seconds"] = time.perf_counter() - call["_started_at"]


class HtmlReport:
    def __init__(self, path: Path, config_path: Path, steps: list[dict[str, Any]]) -> None:
        self.path = path
        self.config_path = config_path
        self.steps = steps
        self.status = "Running"
        self.error: str | None = None
        self.path.parent.mkdir(parents=True, exist_ok=True)

    def write(self) -> None:
        sections = []
        contents = []
        total_input = 0
        total_output = 0
        has_usage = False
        incomplete_steps = 0
        for index, step in enumerate(self.steps, start=1):
            section_id = f"step-{index}"
            question = html.escape(step["user"])
            answer = MARKDOWN.render(step.get("answer") or "(No assistant response received.)")
            status = html.escape(step.get("status", "Pending"))
            duration = step.get("duration_seconds")
            timing = f"{duration:.2f} s" if duration is not None else "Not started"
            usage = step.get("token_usage", {})
            input_tokens = usage.get("input")
            output_tokens = usage.get("output")
            if input_tokens is not None or output_tokens is not None:
                has_usage = True
                total_input += input_tokens if input_tokens is not None else 0
                total_output += output_tokens if output_tokens is not None else 0
            if input_tokens is None or output_tokens is None:
                incomplete_steps += 1
            token_text = "Tokens: Unavailable"
            if input_tokens is not None or output_tokens is not None:
                total = (
                    str(input_tokens + output_tokens)
                    if input_tokens is not None and output_tokens is not None else "Unavailable"
                )
                token_text = (
                    f"Tokens: {total} (input: {input_tokens if input_tokens is not None else 'Unavailable'}, "
                    f"output: {output_tokens if output_tokens is not None else 'Unavailable'})"
                )
            tools = []
            for tool_index, tool in enumerate(step.get("tools", []), start=1):
                tool_name = html.escape(str(tool["name"]))
                tool_args = html.escape(
                    json.dumps(tool.get("arguments"), indent=2, ensure_ascii=False, default=str)
                )
                tool_result = html.escape(
                    json.dumps(tool.get("result"), indent=2, ensure_ascii=False, default=str)
                )
                raw_events = html.escape(
                    json.dumps(tool.get("events", []), indent=2, ensure_ascii=False, default=str)
                )
                tool_duration = tool.get("duration_seconds")
                tool_timing = (
                    f"{tool_duration * 1000:.2f} ms" if tool_duration is not None else "Unavailable"
                )
                tools.append(
                    f'<article class="tool"><h4>{tool_index}. {tool_name}</h4>'
                    f"<p>Duration: {tool_timing}</p>"
                    f"<details><summary>Arguments</summary><pre>{tool_args}</pre></details>"
                    f"<details><summary>Result</summary><pre>{tool_result}</pre></details>"
                    f"<details><summary>Raw MCP/tool events</summary><pre>{raw_events}</pre></details></article>"
                )

            screenshot = ""
            screenshot_name = step.get("screenshot")
            if screenshot_name:
                safe_name = html.escape(screenshot_name, quote=True)
                screenshot = (
                    f'<h3>Screenshot</h3><a href="{safe_name}">'
                    f'<img class="screenshot" src="{safe_name}" alt="Screenshot after step {index}"></a>'
                )

            expected = step.get("expected_tool")
            expected_text = ""
            if expected is not None:
                expected_text = f"<p>Expected tool: <code>{html.escape(str(expected))}</code></p>"

            contents.append(f'<li><a href="#{section_id}">Step {index}: {question}</a></li>')
            sections.append(
                f'<section id="{section_id}"><h2>Step {index}</h2>'
                f'<p class="status">{status} | {timing} | {token_text}</p>'
                f"<h3>User</h3><p>{question}</p>{expected_text}"
                f"<h3>Assistant</h3><div class=\"answer\">{answer}</div>"
                f"<h3>MCP and tool calls</h3>{''.join(tools) or '<p>No tool calls recorded.</p>'}"
                f"{screenshot}</section>"
            )

        total_token_text = "Total tokens: Unavailable"
        if has_usage:
            total_token_text = (
                f"Total tokens: {total_input + total_output} "
                f"(input: {total_input}, output: {total_output})"
            )
            if incomplete_steps:
                total_token_text += f" (partial: usage missing for {incomplete_steps} step(s))"

        error_section = (
            f'<section id="error"><h2>Error</h2><pre>{html.escape(self.error)}</pre></section>'
            if self.error else ""
        )
        document = (
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">"
            '<meta name="viewport" content="width=device-width, initial-scale=1">'
            "<title>RDFGlance Chat Test Report</title>"
            "<style>body{font:16px system-ui,sans-serif;max-width:1000px;margin:2rem auto;padding:0 1rem}"
            "pre{white-space:pre-wrap;overflow-wrap:anywhere;background:#f4f4f4;padding:1rem}"
            "section{border-top:1px solid #bbb;padding:1rem 0;scroll-margin-top:1rem}"
            ".status{color:#555}.answer{overflow-x:auto}.answer table{border-collapse:collapse}"
            ".answer th,.answer td{border:1px solid #bbb;padding:.4rem .6rem;text-align:left}"
            ".tool{border-left:3px solid #bbb;padding-left:1rem}"
            ".screenshot{max-width:100%;height:auto;border:1px solid #bbb}</style></head><body>"
            "<h1>RDFGlance Chat Test Report</h1>"
            f"<p>Configuration: {html.escape(str(self.config_path))}</p>"
            f'<p class="status">{total_token_text}</p>'
            f'<p class="status">{html.escape(self.status)}</p><nav><h2>Steps</h2><ol>'
            f"{''.join(contents)}</ol></nav>{''.join(sections)}{error_section}</body></html>"
        )
        self.path.write_text(document, encoding="utf-8")


def expected_tool_names(value: Any) -> list[str]:
    if isinstance(value, str):
        return [value]
    return value


def tool_name_matches(actual: str, expected: str) -> bool:
    actual = actual.casefold()
    expected = expected.casefold()
    return actual == expected or actual.endswith(f"-{expected}") or actual.endswith(f".{expected}")


def build_prompt(step: dict[str, Any], screenshot_path: Path | None, dataset: Path) -> str:
    prompt = step["user"]
    relative_dataset = Path("sample-rdf-data") / "programming_languages.ttl"
    normalized_prompt = prompt.replace("\\", "/")
    if relative_dataset.as_posix() in normalized_prompt:
        prompt = normalized_prompt.replace(relative_dataset.as_posix(), str(dataset.resolve()))

    if screenshot_path is not None:
        prompt += (
            "\n\nAfter answering, invoke the RDFGlance MCP tool "
            "`rdfglance-take_screen_shot` with `target_file_location` set to "
            f"`{screenshot_path.resolve()}`. This must be an actual MCP tool call; "
            "do not substitute a description or another screenshot mechanism."
        )
    return prompt


async def run_chat(
    steps: list[dict[str, Any]],
    executable: Path,
    dataset: Path,
    timeout: float,
    model: str | None,
    report: HtmlReport,
) -> None:
    try:
        from copilot import CopilotClient, RuntimeConnection
        from copilot.session import PermissionHandler
    except ImportError as error:
        raise RuntimeError(
            "The GitHub Copilot SDK is required; install it with "
            '"python -m pip install -r tests/requirements-chat-test.txt".'
        ) from error

    server_config = {
        "type": "local",
        "command": str(executable.resolve()),
        "args": ["--transport", "stdio"],
        "tools": ["*"],
        "timeout": max(1, int(timeout * 1000)),
    }
    session_options: dict[str, Any] = {
        "working_directory": str(ROOT),
        "skills": {"directories": [str(ROOT / ".github" / "skills")]},
        "tools": {
            "available_tools": [
                "mcp:rdfglance-wg_get_nodes",
                "mcp:rdfglance-wg_find_nodes",
                "mcp:rdfglance-wg_find_shortest_connection",
                "mcp:rdfglance-wg_get_edges",
                "mcp:rdfglance-wg_layout",
                "mcp:rdfglance-wg_undo",
                "mcp:rdfglance-wg_redo",
                "mcp:rdfglance-wg_export_svg",
                "mcp:rdfglance-wg_export_nodes",
                "mcp:rdfglance-wg_export_edges",
                "mcp:rdfglance-wg_add_nodes",
                "mcp:rdfglance-wg_remove_nodes",
                "mcp:rdfglance-wg_remove_unconnected",
                "mcp:rdfglance-wg_add_type_instances",
                "mcp:rdfglance-wg_set_hidden_predicates",
                "mcp:rdfglance-wg_expand",
                "mcp:rdfglance-wg_set_view",
                "mcp:rdfglance-wg_info",
                "mcp:rdfglance-wg_clean",
                "mcp:rdfglance-wg_run_algorithm",
                "mcp:rdfglance-statistics_info",
                "mcp:rdfglance-get_statistics_data",
                "mcp:rdfglance-export_statistics_data",
                "mcp:rdfglance-get_clustering_info",
                "mcp:rdfglance-get_cluster_members",
                "mcp:rdfglance-wg_reset_statistics",
                "mcp:rdfglance-get_view_context",
                "mcp:rdfglance-switch_display",
                "mcp:rdfglance-load_data",
                "mcp:rdfglance-load_data_directory",
                "mcp:rdfglance-load_data_from_url",
                "mcp:rdfglance-save_project",
                "mcp:rdfglance-load_project",
                "mcp:rdfglance-reset_data",
                "mcp:rdfglance-get_dataset_profile",
                "mcp:rdfglance-get_type_info",
                "mcp:rdfglance-find_shortest_type_paths",
                "mcp:rdfglance-get_prefixes",
                "mcp:rdfglance-take_screen_shot",
                "mcp:rdfglance-show_type_instances",
                "mcp:rdfglance-get_type_instance_range",
                "mcp:rdfglance-type_instance_info",
                "mcp:rdfglance-type_instances_export",
                "mcp:rdfglance-type_instances_value_statistics",
                "mcp:rdfglance-query_run",
                "mcp:rdfglance-query_info",
                "mcp:rdfglance-query_reset",
                "mcp:rdfglance-query_export",
                "mcp:rdfglance-query_get_range",
                "mcp:rdfglance-show_node",
                "mcp:rdfglance-search",
                "mcp:rdfglance-get_node_info",
            ],
        },
        "mcp": {
            "servers": {"rdfglance": server_config},
            "disabled_servers": [
               "filesystem",
                "github",
            ]
        },
        "permissions": {"on_request": PermissionHandler.approve_all},
        "system_message": {
            "mode": "append",
            "content": MCP_ONLY_INSTRUCTIONS,
        },
    }
    if model:
        session_options["model"] = model

    recorder = EventRecorder()
    print("Starting Copilot agent...", flush=True)
    async with CopilotClient(mode="coding-agent",
        runtime=RuntimeConnection.for_default()) as client:
        print("Copilot agent started; connecting to RDFGlance MCP...", flush=True)
        async with await client.create_session(**session_options) as session:
            print(f"RDFGlance MCP connected; running {len(steps)} chat step(s).", flush=True)
            recorder.verbose = True
            session.on(recorder.on_event)
            for index, step in enumerate(steps, start=1):
                print(f"Asking question {index}/{len(steps)}: {step['user']}", flush=True)
                report_step = {
                    "user": step["user"],
                    "expected_tool": step.get("expected_tool"),
                    "tools": [],
                    "status": "Running",
                }
                report.steps.append(report_step)
                event_step = recorder.begin_step()
                screenshot_path = None
                if step.get("take_screen_shot"):
                    screenshot_path = report.path.parent / f"screenshot-{index:03d}.png"
                    print("Screenshot requested; it will be captured by the RDFGlance MCP tool.", flush=True)

                prompt = build_prompt(step, screenshot_path, dataset)
                started_at = time.perf_counter()
                try:
                    report.write()
                    response = await session.send_and_wait(prompt, timeout=timeout)
                    report_step["duration_seconds"] = time.perf_counter() - started_at
                    response_data = to_jsonable(getattr(response, "data", None))
                    answer = (
                        field_value(response_data, "content", "message")
                        if isinstance(response_data, dict)
                        else None
                    )
                    if not isinstance(answer, str) or not answer:
                        messages = event_step["assistant_messages"]
                        answer = messages[-1] if messages else None
                    report_step["answer"] = answer

                    for tool in event_step["tools"]:
                        tool.pop("_started_at", None)
                    report_step["tools"] = event_step["tools"]
                    tool_names = [str(tool["name"]) for tool in event_step["tools"]]

                    expected = step.get("expected_tool")
                    missing = [
                        name
                        for name in expected_tool_names(expected)
                        if not any(tool_name_matches(actual, name) for actual in tool_names)
                    ] if expected is not None else []
                    if missing:
                        raise RuntimeError(
                            f"Chat step {index} did not call expected MCP tool(s): {', '.join(missing)}"
                        )

                    if screenshot_path is not None:
                        screenshot_calls = [
                            tool for tool in event_step["tools"]
                            if tool_name_matches(str(tool["name"]), "take_screen_shot")
                        ]
                        if not screenshot_calls:
                            raise RuntimeError(
                                f"Chat step {index} requested a screenshot but did not call "
                                "the RDFGlance take_screen_shot MCP tool."
                            )
                        if not screenshot_path.is_file():
                            raise RuntimeError(
                                f"take_screen_shot was called but did not create {screenshot_path}."
                            )
                        report_step["screenshot"] = screenshot_path.name
                        print(f"Screenshot saved: {screenshot_path}", flush=True)

                    report_step["status"] = "Passed"
                    print(f"Question {index}/{len(steps)} completed.", flush=True)
                except Exception as error:
                    report_step["duration_seconds"] = time.perf_counter() - started_at
                    messages = event_step["assistant_messages"]
                    if not report_step.get("answer") and messages:
                        report_step["answer"] = messages[-1]
                    for tool in event_step["tools"]:
                        tool.pop("_started_at", None)
                    report_step["tools"] = event_step["tools"]
                    report_step["status"] = "Failed"
                    report.error = f"Chat step {index}: {type(error).__name__}: {error}"
                    report.status = "Failed"
                    break
                finally:
                    recorder.current_step = None
                    report_step["token_usage"] = event_step["token_usage"]
                    report.write()


def main() -> int:
    parser = argparse.ArgumentParser(description="Run an RDFGlance Copilot chat test from YAML")
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG, help="YAML chat-test file")
    parser.add_argument("--executable", type=Path, default=DEFAULT_EXECUTABLE, help="RDFGlance MCP executable")
    parser.add_argument("--dataset", type=Path, default=DEFAULT_DATASET, help="Dataset path used to resolve the sample YAML path")
    parser.add_argument("--timeout", type=float, default=300, help="Per-question timeout in seconds")
    parser.add_argument("--model", help="Copilot model name; defaults to the SDK/runtime default")
    parser.add_argument("--report", type=Path, default=DEFAULT_REPORT, help="HTML report output path")
    parser.add_argument("--validate-only", action="store_true", help="Validate YAML without starting Copilot")
    args = parser.parse_args()

    if args.timeout <= 0:
        parser.error("--timeout must be positive")

    config_path = args.config.resolve()
    try:
        steps = load_chat_test(config_path)
    except (OSError, RuntimeError, ValueError) as error:
        parser.error(str(error))

    if args.validate_only:
        print(f"Valid YAML: {config_path} ({len(steps)} chat steps)")
        return 0
    if not args.executable.is_file():
        parser.error(
            f"Executable not found: {args.executable}. "
            'Build it first with "cargo build --package rdf-glance-desktop-mcp".'
        )
    if not args.dataset.is_file():
        parser.error(f"Dataset not found: {args.dataset}")

    report = HtmlReport(args.report.resolve(), config_path, [])
    try:
        asyncio.run(
            run_chat(
                steps,
                args.executable,
                args.dataset,
                args.timeout,
                args.model,
                report,
            )
        )
        if report.error is not None:
            print(f"Chat test failed: {report.error}. Report: {report.path}", file=sys.stderr)
            return 1
        report.status = "Passed"
        print(f"Chat test passed. Report: {report.path}")
        return 0
    except Exception as error:
        if report.error is None:
            report.error = f"{type(error).__name__}: {error}"
        report.status = f"Failed: {error}"
        print(f"Chat test failed: {error}", file=sys.stderr)
        return 1
    finally:
        report.write()


if __name__ == "__main__":
    sys.exit(main())
