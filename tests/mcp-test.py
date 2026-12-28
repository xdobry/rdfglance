import argparse
from contextlib import contextmanager
import csv
import html
import json
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PERSON_TYPE = "dbo:Person"
PERSON_IRI = "dbr:Niklaus_Wirth"
PERSON_LABEL = "Niklaus Wirth"
TOOLS_WITHOUT_SCREENSHOTS = [
	"get_dataset_profile",
	"get_view_context",
	"get_type_info",
	"get_node_info",
	"get_prefixes",
	"get_instance_range",
	"get_type_instance_range",
	"type_instance_info",
	"type_instances_export",
	"wg_info",
	"wg_get_nodes",
	"wg_find_nodes",
	"wg_find_shortest_connection",
	"wg_get_edges",
	"wg_export_svg",
	"wg_export_nodes",
	"wg_export_edges",
	"export_statistics_data",
	"get_clustering_info",
	"get_cluster_members",
	"wg_clean",
	"wg_set_hidden_predicates",
	"wg_add_type_instances",
	"statistics_info",
	"get_statistics_data",
	"get_clustering_info",
	"get_cluster_members",
	"query_info",
	"query_run_aggregate",
	"query_reset",
	"query_get_range",
	"query_export",
	"save_project",
	"find_shortest_type_paths",
	"type_instances_value_statistics",
]


class HtmlReport:
	def __init__(self, directory):
		self.directory = directory
		if directory.exists():
			shutil.rmtree(directory)
		directory.mkdir(parents=True)
		self.tools = []
		self.calls = []
		self.current_chapter = "setup"
		self.status = "Running"
		self.write()

	@contextmanager
	def chapter(self, name):
		previous_chapter = self.current_chapter
		self.current_chapter = name
		try:
			yield
		finally:
			self.current_chapter = previous_chapter

	def parameters(self, title, value):
		formatted = html.escape(json.dumps(value, indent=2, ensure_ascii=False))
		return f'<details class="mb-3"><summary>{title}</summary><pre class="bg-light border p-3 mt-2">{formatted}</pre></details>'

	def write(self):
		contents = []
		chapter_sections = []
		grouped_calls = {}
		for number, call in enumerate(self.calls, start=1):
			grouped_calls.setdefault(call["chapter"], []).append((number, call))
		for chapter_number, (chapter_name, calls) in enumerate(grouped_calls.items(), start=1):
			chapter_id = f"chapter-{chapter_number}"
			chapter_title = html.escape(chapter_name)
			call_links = []
			call_sections = []
			for number, call in calls:
				name = html.escape(call["name"])
				call_links.append(f'<li><a href="#call-{number}">{number}. {name}</a></li>')
				image = ""
				if call.get("screenshot"):
					filename = html.escape(call["screenshot"], quote=True)
					image = f'<a href="{filename}"><img class="img-fluid border mb-3" src="{filename}" alt="Application after {name}" loading="lazy"></a>'
				call_sections.append(
					f'<section id="call-{number}" class="border-bottom py-3"><h4>{number}. {name}</h4>'
					+ f'<p class="text-secondary">Call Time: {call["duration_seconds"] * 1000:.2f} ms</p>'
					+ self.parameters("Input Parameters", call["arguments"])
					+ self.parameters("Output Parameters", call["output"])
					+ image + '</section>'
				)
			contents.append(
				f'<li><a href="#{chapter_id}">{chapter_title}</a><ul>'
				+ ''.join(call_links) + '</ul></li>'
			)
			chapter_sections.append(
				f'<section id="{chapter_id}" class="border-top py-4"><h3>{chapter_title}</h3>'
				+ '<div class="ms-4 border-start ps-3">' + ''.join(call_sections) + '</div></section>'
			)
		tool_items = ''.join(
			f'<li class="mb-3"><strong>{html.escape(tool["name"])}</strong>'
			f'<p>{html.escape(tool.get("description", ""))}</p>'
			+ self.parameters("Tool Definition", tool) + '</li>'
			for tool in self.tools
		)
		document = (
			'<!doctype html><html lang="en"><head><meta charset="utf-8">'
			'<meta name="viewport" content="width=device-width, initial-scale=1">'
			'<title>RDFGlance MCP Test Report</title>'
			'<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/css/bootstrap.min.css">'
			'<style>pre{max-height:32rem;overflow:auto}summary{cursor:pointer}section{scroll-margin-top:1rem}</style>'
			'</head><body><main class="container py-4"><h1>RDFGlance MCP Test Report</h1>'
			f'<p class="alert alert-secondary">{html.escape(self.status)}</p>'
			'<nav aria-label="Contents"><h2>Contents</h2><ul><li><a href="#tools">Tools</a></li>'
			'<li><a href="#calls">Python test chapters</a><ul>' + ''.join(contents) + '</ul></li></ul></nav>'
			'<section id="tools" class="border-top py-4"><h2>Tools</h2><ul>' + tool_items + '</ul></section>'
			'<h2 id="calls">Python test chapters</h2>' + ''.join(chapter_sections) + '</main></body></html>'
		)
		(self.directory / "index.html").write_text(document, encoding="utf-8")


class StdioClient:
	def __init__(self, process, timeout, report):
		self.process = process
		self.timeout = timeout
		self.report = report
		self.messages = queue.Queue()
		self.next_id = 1
		self.called_tools = set()
		threading.Thread(target=self._read_messages, daemon=True).start()

	def _read_messages(self):
		try:
			for line in self.process.stdout:
				try:
					self.messages.put(json.loads(line))
				except json.JSONDecodeError as error:
					self.messages.put(RuntimeError(f"Invalid JSON from server: {line!r}: {error}"))
					return
		finally:
			self.messages.put(EOFError("MCP server closed stdout"))

	def send(self, message):
		self.process.stdin.write(json.dumps(message, ensure_ascii=False) + "\n")
		self.process.stdin.flush()

	def request(self, method, params=None):
		request_id = self.next_id
		self.next_id += 1
		message = {"jsonrpc": "2.0", "id": request_id, "method": method}
		if params is not None:
			message["params"] = params
		self.send(message)
		deadline = time.monotonic() + self.timeout
		while True:
			try:
				response = self.messages.get(timeout=max(0, deadline - time.monotonic()))
			except queue.Empty as error:
				raise TimeoutError(f"Timed out waiting for {method}") from error
			if isinstance(response, Exception):
				raise response
			if response.get("id") != request_id:
				if "id" in response and "method" in response:
					raise RuntimeError(f"Unexpected server request: {response}")
				continue
			if "error" in response:
				raise RuntimeError(f"{method} failed: {response['error']}")
			result = response["result"]
			if result.get("isError"):
				raise RuntimeError(f"{method} returned a tool error: {result}")
			return result

	def call_tool(self, name, arguments=None):
		arguments = arguments or {}
		self.called_tools.add(name)
		call = {"name": name, "arguments": arguments, "output": None, "chapter": self.report.current_chapter}
		if name != "take_screen_shot":
			self.report.calls.append(call)
		started_at = time.perf_counter()
		try:
			result = self.request("tools/call", {"name": name, "arguments": arguments})
			call["output"] = result
			content = result.get("structuredContent")
			if content is None:
				content = json.loads(result["content"][0]["text"])
			return content
		except Exception as error:
			call["output"] = {"error": str(error), "response": call["output"]}
			raise
		finally:
			call["duration_seconds"] = time.perf_counter() - started_at
			self.report.write()
			if name != "take_screen_shot" and name not in TOOLS_WITHOUT_SCREENSHOTS:
				filename = f'screenshot-{len(self.report.calls):04d}.png'
				try:
					self.call_tool("take_screen_shot", {
						"target_file_location": str((self.report.directory / filename).resolve()),
					})
					if not (self.report.directory / filename).is_file():
						raise RuntimeError(f"Screenshot was not created: {filename}")
					call["screenshot"] = filename
				finally:
					self.report.write()


def initialize(client):
	client.request("initialize", {
		"protocolVersion": "2024-11-05",
		"capabilities": {},
		"clientInfo": {"name": "rdfglance-stdio-test", "version": "1.0"},
	})
	client.send({"jsonrpc": "2.0", "method": "notifications/initialized"})


def list_tools(client):
	cursor = None
	while True:
		result = client.request("tools/list", {"cursor": cursor} if cursor else {})
		client.report.tools.extend(result["tools"])
		client.report.write()
		cursor = result.get("nextCursor")
		if not cursor:
			return


def wait_for_dataset(client, timeout):
	deadline = time.monotonic() + timeout
	while True:
		profile = client.call_tool("get_dataset_profile")
		if any(item.get("iri") == PERSON_TYPE for item in profile.get("types", [])):
			return profile
		if time.monotonic() >= deadline:
			raise TimeoutError(f"Dataset did not load type {PERSON_TYPE} within {timeout} seconds")
		time.sleep(0.5)


def check(condition, message):
	if not condition:
		raise RuntimeError(message)


def test_data_tools(client, dataset):
	reset = client.call_tool("reset_data")
	check(reset["nodes"] == 0, "Expected an empty dataset after reset_data")
	profile = client.call_tool("get_dataset_profile")
	check(profile["nodes"] == 0 and not profile["types"], "Dataset profile was not cleared")
	loaded = client.call_tool("load_data", {"file": str(dataset.resolve())})
	check(loaded["nodes"] > 0, "Expected nodes after load_data")
	counts = {"nodes", "unique_predicates", "unique_types", "properties", "references"}
	check(set(loaded) == counts | {"suggestions"}, "Unexpected load_data result fields")
	check(loaded["suggestions"] == ["use tool get_dataset_profile to get dataset derived schema information"], "Unexpected load_data suggestions")
	profile = client.call_tool("get_dataset_profile")
	check(all(profile[field] == loaded[field] for field in counts), "Loaded dataset counts do not match profile")
	person = next((item for item in profile["types"] if item["iri"] == PERSON_TYPE), None)
	check(person is not None and person["properties"], "Person type or its data properties not found")
	check(client.call_tool("get_dataset_profile", {"include_data_properties": True}) == profile, "Explicit profile default differs")
	without_properties = client.call_tool("get_dataset_profile", {"include_data_properties": False})
	check(all("properties" not in item for item in without_properties["types"]), "Profile included data properties")
	check(without_properties == {**profile, "types": [{key: value for key, value in item.items() if key != "properties"} for item in profile["types"]]}, "Profile changed beyond data properties")
	type_info = client.call_tool("get_type_info", {"type_iri": PERSON_TYPE})
	check(type_info == person, "Type info does not match dataset profile")
	check(client.call_tool("get_type_info", {"type_iri": PERSON_TYPE, "include_data_properties": True}) == person, "Explicit type info default differs")
	type_without_properties = client.call_tool("get_type_info", {"type_iri": PERSON_TYPE, "include_data_properties": False})
	check(type_without_properties == {key: value for key, value in person.items() if key != "properties"}, "Type info changed beyond data properties")
	for type_iri in ["dbo:MissingType", "http://dbpedia.org/ontology/Person"]:
		try:
			client.call_tool("get_type_info", {"type_iri": type_iri})
		except RuntimeError as error:
			check("Type not found" in str(error), f"Unexpected error for {type_iri}: {error}")
		else:
			raise RuntimeError(f"Expected an error for type {type_iri}")


def test_importing_files(client, dataset):
	client.call_tool("reset_data")
	with tempfile.TemporaryDirectory() as temp_dir:
		directory = Path(temp_dir) / "rdf-files"
		nested = directory / "nested"
		nested.mkdir(parents=True)
		shutil.copyfile(dataset, nested / dataset.name)
		loaded = client.call_tool("load_data_directory", {"directory": str(directory.resolve())})
		check(loaded["nodes"] > 0, "Expected nodes after load_data_directory")
		check(loaded["unique_types"] > 0, "Expected types after load_data_directory")

	client.call_tool("reset_data")
	try:
		client.call_tool("load_data_from_url", {"url": "http://127.0.0.1/data.ttl"})
	except RuntimeError as error:
		check("private or local IP addresses" in str(error), f"Unexpected URL validation error: {error}")
	else:
		raise RuntimeError("Expected load_data_from_url to reject a private IP address")

	client.call_tool("load_data", {"file": str(dataset.resolve())})
	profile = client.call_tool("get_dataset_profile")
	check(profile["nodes"] > 0, "Could not restore the dataset after import tests")


def test_project_storage(client, dataset):
	client.call_tool("reset_data")
	client.call_tool("load_data", {"file": str(dataset.resolve())})
	profile = client.call_tool("get_dataset_profile")
	with tempfile.TemporaryDirectory() as temp_dir:
		project_file = (Path(temp_dir) / "sample.rdfglance").resolve()
		file_name = str(project_file)
		check(client.call_tool("save_project", {"file_name": file_name}) == file_name, "save_project returned an unexpected path")
		check(project_file.is_file() and project_file.stat().st_size > 0, "save_project did not create its file")
		try:
			client.call_tool("save_project", {"file_name": file_name})
		except RuntimeError as error:
			check("already exists" in str(error), f"Unexpected duplicate-save error: {error}")
		else:
			raise RuntimeError("Expected save_project to protect an existing project")
		try:
			client.call_tool("load_project", {"file_name": file_name})
		except RuntimeError as error:
			check("already loaded" in str(error), f"Unexpected project replacement error: {error}")
		else:
			raise RuntimeError("Expected load_project to require replace_current")
		check(
			client.call_tool("load_project", {"file_name": file_name, "replace_current": True}) == file_name,
			"load_project returned an unexpected path",
		)
	loaded = client.call_tool("get_dataset_profile")
	check(all(loaded[field] == profile[field] for field in ("nodes", "unique_predicates", "unique_types", "properties", "references")), "Project load changed dataset counts")


def test_shortest_type_paths(client):
	result = client.call_tool("find_shortest_type_paths", {
		"source_type": "dbo:ProgrammingLanguage",
		"target_type": PERSON_TYPE,
	})
	check(result["reachable"] and result["shortest_path_length"] == 1, "Expected a direct ProgrammingLanguage-to-Person type path")
	check(any(
		path["types"] == ["dbo:ProgrammingLanguage", PERSON_TYPE]
		and any(step["predicate"] == "dbo:designer" for step in path["steps"])
		for path in result["paths"]
	), "Expected a designer path from ProgrammingLanguage to Person")


def test_get_prefixes(client):
	prefixes = client.call_tool("get_prefixes")
	check(isinstance(prefixes, dict), "Expected get_prefixes to return a prefix map")
	check(prefixes.get("dbr") == "http://dbpedia.org/resource/", "DBpedia resource prefix is missing")
	check(prefixes.get("dbo") == "http://dbpedia.org/ontology/", "DBpedia ontology prefix is missing")
	check(prefixes.get("rdfs") == "http://www.w3.org/2000/01/rdf-schema#", "RDF Schema prefix is missing")


def test_working_graph_tools(client):
	graph = client.call_tool("switch_display", { "display_type": "graph"})
	graph = client.call_tool("wg_clean")
	check(graph["node_count"] == 0 and graph["edge_count"] == 0, "Working graph was not cleared")
	check(graph["selected_nodes"] == [], "Empty working graph must have no selected nodes")
	check(graph["semantic_zoom_available"] is False and graph["semantic_zoom_level"] == 1, "Unexpected initial semantic zoom state")
	check(graph["highlight_selected"] is False, "Unexpected initial highlight setting")
	empty = client.call_tool("show_type_instances", {"type_name": PERSON_TYPE, "scope": "working_graph"})
	check(empty["count"] == 0, "Empty working graph must return no instances")
	check(client.call_tool("get_type_instance_range", {"from": 0, "to": 10})["rows"] == [], "Empty working graph table contains rows")
	default_dataset = client.call_tool("show_type_instances", {"type_name": PERSON_TYPE})
	explicit_dataset = client.call_tool("show_type_instances", {"type_name": PERSON_TYPE, "scope": "dataset"})
	check(default_dataset == explicit_dataset and default_dataset["count"] > 1, "Dataset scope or its default is incorrect")
	dataset_rows = client.call_tool("get_type_instance_range", {"from": 0, "to": 100, "columns": ["label"]})["rows"]
	outside_label = next(row[1] for row in dataset_rows if row[0] != PERSON_IRI and row[1] and row[1] != PERSON_LABEL)
	client.call_tool("wg_set_view", {})
	graph = client.call_tool("wg_add_nodes", {"nodes": [PERSON_IRI]})
	check(graph["node_count"] == 1 and graph["edge_count"] == 0, "Expected one person in the working graph")
	check(any(item["iri"] == PERSON_TYPE and item["count"] == 1 for item in graph["types"]), "Person type not found in working graph")
	graph = client.call_tool("wg_expand", {
		"nodes": [PERSON_IRI],
		"types": ["dbo:ProgrammingLanguage"],
		"predicates": [{"predicate": "dbo:designer", "direction": "reverse"}],
	})
	check(graph["node_count"] == 8, "Expected Wirth and seven programming languages")
	check(any(item["iri"] == "dbo:designer" and item["count"] == 7 for item in graph["predicates"]), "Expected seven designer edges")
	found = client.call_tool("wg_find_nodes", {"nodes_list": [PERSON_IRI, "dbr:MissingNode"]})
	check(found["found_list"] == [PERSON_IRI] and found["no_found_list"] == ["dbr:MissingNode"], "Working graph membership check failed")
	check(not found["all_found"], "Missing graph node was reported as found")
	connection = client.call_tool("wg_find_shortest_connection", {
		"nodes": [PERSON_IRI, "dbr:Active_Oberon"],
		"direction": "both",
	})
	check(connection["reachable"] and connection["shortest_path_length"] == 1, "Expected a direct Wirth-Active-Oberon connection")
	check(not connection["added_to_working_graph"], "Read-only shortest connection unexpectedly changed the working graph")
	nodes = client.call_tool("wg_get_nodes", {"type_iri": PERSON_TYPE, "limit": 1})
	check(nodes["total_rows"] == 1 and len(nodes["nodes"]) == 1, "Person node filtering failed")
	check(nodes["nodes"][0]["iri"] == PERSON_IRI and PERSON_TYPE in nodes["nodes"][0]["types"], "Incorrect graph node")
	first = client.call_tool("wg_get_nodes", {"limit": 3})
	second = client.call_tool("wg_get_nodes", {"offset": 3, "limit": 5})
	check(first["total_rows"] == 8 and first["returned_rows"] == 3 and len(first["nodes"]) == 3 and len(second["nodes"]) == 5, "Node pagination failed")
	check(len({node["iri"] for node in first["nodes"] + second["nodes"]}) == 8, "Node pages overlap")
	check(client.call_tool("wg_get_nodes", {"offset": 100})["nodes"] == [], "Out-of-range node page should be empty")
	edges = client.call_tool("wg_get_edges", {"nodes": [PERSON_IRI], "predicates": ["dbo:designer"], "limit": 3})
	check(edges["total_rows"] == 7 and edges["returned_rows"] == 3 and len(edges["edges"]) == 3, "Edge filters or pagination failed")
	check(all(edge["target"] == PERSON_IRI and edge["predicate"] == "dbo:designer" and not edge["hidden"] for edge in edges["edges"]), "Incorrect graph edges")
	layout = client.call_tool("wg_layout", {"algorithm": "linear_horizontal"})
	check(layout["node_count"] == graph["node_count"] and layout["edge_count"] == graph["edge_count"], "Layout changed graph contents")
	undo = client.call_tool("wg_undo")
	check(undo["applied"] and undo["can_redo"] and undo["node_count"] < graph["node_count"], "Graph undo failed")
	redo = client.call_tool("wg_redo")
	check(redo["applied"] and redo["can_undo"] and redo["node_count"] == graph["node_count"] and redo["edge_count"] == graph["edge_count"], "Graph redo failed")
	persons = client.call_tool("show_type_instances", {"type_name": PERSON_TYPE, "scope": "working_graph"})
	check(persons["count"] == 1, "Working graph person selection included other nodes")
	rows = client.call_tool("get_type_instance_range", {"from": 0, "to": 10, "columns": ["label"]})
	check(rows["rows"] == [[PERSON_IRI, PERSON_LABEL]], "Working graph person table is incorrect")
	for label, expected in [(PERSON_LABEL, 1), (outside_label, 0), ("not a matching label", 0)]:
		filtered = client.call_tool("show_type_instances", {
			"type_name": PERSON_TYPE, "scope": "working_graph",
			"filters": [{"attribute": "rdfs:label", "operator": "Equals", "value": label}],
		})
		check(filtered["count"] == expected, "Working graph property filter returned an unexpected count")
		rows = client.call_tool("get_type_instance_range", {"from": 0, "to": 10, "columns": []})["rows"]
		check(rows == ([[PERSON_IRI]] if expected else []), "Working graph property filter returned incorrect rows")
	person_info = client.call_tool("get_node_info", {"node_iris": [PERSON_IRI]})[0]
	designer_degree = sum(ref["predicate"] == "dbo:designer" for ref in person_info["reverse_references"])
	for minimum, expected in [(designer_degree, 1), (designer_degree + 1, 0)]:
		filtered = client.call_tool("show_type_instances", {
			"type_name": PERSON_TYPE, "scope": "working_graph",
			"degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": minimum}],
		})
		check(filtered["count"] == expected, "Working graph degree filter returned an unexpected count")
	languages = client.call_tool("show_type_instances", {
		"type_name": "dbo:ProgrammingLanguage", "scope": "working_graph",
		"sort_by": {"kind": "property", "predicate": "rdfs:label", "order": "asc"},
	})
	rows = client.call_tool("get_type_instance_range", {"from": 0, "to": 10, "columns": ["label"]})["rows"]
	check(languages["count"] == 7 and len(rows) == 7, "Working graph language selection is incorrect")
	check([row[1] for row in rows] == sorted(row[1] for row in rows), "Working graph rows are not sorted by label")
	hidden = client.call_tool("wg_set_hidden_predicates", {"hidden_predicates": ["dbo:designer"]})
	check(hidden["hidden_edge_count"] == 7, "Expected seven hidden designer edges")
	check(hidden["visible_edge_count"] + hidden["hidden_edge_count"] == hidden["edge_count"], "Visible and hidden edge counts do not add up")
	check(hidden["hidden_predicates"] == ["dbo:designer"], "Hidden predicate state was not returned")
	check(
		any(item["iri"] == "dbo:designer" and item["hidden_count"] == 7 and item["visible_count"] == 0 for item in hidden["predicates"]),
		"Per-predicate hidden edge counts are incorrect",
	)
	hidden_edges = client.call_tool("wg_get_edges", {"predicates": ["dbo:designer"], "include_hidden": True})
	check(hidden_edges["total_rows"] == 7 and all(edge["hidden"] for edge in hidden_edges["edges"]), "Hidden edge listing failed")
	check(client.call_tool("wg_get_edges", {"predicates": ["dbo:designer"]})["total_rows"] == 0, "Hidden edges should be excluded by default")
	with tempfile.TemporaryDirectory() as temp_dir:
		export_rows = {}
		for tool, filename in [("wg_export_svg", "graph.svg"), ("wg_export_nodes", "nodes.csv"), ("wg_export_edges", "edges.csv")]:
			path = Path(temp_dir) / filename
			check(client.call_tool(tool, {"file_name": str(path)}) == str(path), f"{tool} did not return its path")
			check(path.is_file(), f"{tool} did not create its file")
			if tool == "wg_export_svg":
				check(ET.parse(path).getroot().tag == "{http://www.w3.org/2000/svg}svg", "SVG export is invalid")
			else:
				with path.open(encoding="utf-8", newline="") as export_file:
					csv_rows = list(csv.reader(export_file))
				export_rows[tool] = csv_rows
				if tool == "wg_export_nodes":
					check(csv_rows[0] == ["id", "iri", "type", "label"] and len(csv_rows) == graph["node_count"] + 1, "Node CSV export is incorrect")
					check(any(row[1] == PERSON_IRI for row in csv_rows[1:]), "Node CSV omitted Wirth")
				else:
					check(csv_rows[0] == ["source", "target", "predicate"] and len(csv_rows) == hidden["visible_edge_count"] + 1, "Edge CSV export included hidden edges")
		ids = {row[0] for row in export_rows["wg_export_nodes"][1:]}
		check(all(row[0] in ids and row[1] in ids for row in export_rows["wg_export_edges"][1:]), "CSV edge endpoints do not match exported nodes")
		try:
			client.call_tool("wg_export_nodes", {"file_name": str(Path(temp_dir) / "missing" / "nodes.csv")})
		except RuntimeError:
			pass
		else:
			raise RuntimeError("Expected an export error for a missing directory")
	graph = client.call_tool("wg_set_hidden_predicates", {"hidden_predicates": []})
	check(graph["hidden_edge_count"] == 0 and graph["visible_edge_count"] == graph["edge_count"], "Empty hidden list should show all edges")
	info = client.call_tool("wg_info")
	check(info == graph, "Working graph information does not match the expanded graph")
	view = client.call_tool("wg_set_view", {
		"selected_nodes": [PERSON_IRI], "highlight_selected": True, "viewport": "fit_selection",
	})
	check(view["selected_nodes"] == [PERSON_IRI] and view["highlight_selected"], "View selection or highlighting was not set")
	selected = client.call_tool("wg_get_nodes", {"selected_only": True})
	check(selected["total_rows"] == 1 and selected["nodes"][0]["iri"] == PERSON_IRI, "Selected node filter failed")
	check(view["node_count"] == graph["node_count"] and view["edge_count"] == graph["edge_count"], "View changed graph contents")
	view = client.call_tool("wg_set_view", {"selected_nodes": None, "viewport": "fit_all"})
	check(view["selected_nodes"] == [PERSON_IRI] and not view["highlight_selected"], "Null selection or highlight default is incorrect")
	for parameters in [{"selected_nodes": ["dbr:MissingNode"]}, {"semantic_zoom": 0}, {"semantic_zoom": 2}]:
		try:
			client.call_tool("wg_set_view", parameters)
		except RuntimeError:
			pass
		else:
			raise RuntimeError(f"Expected invalid view parameters to fail: {parameters}")
	check(client.call_tool("wg_info")["selected_nodes"] == [PERSON_IRI], "Invalid view request changed selection")
	result = client.call_tool("wg_run_algorithm", {"algorithm": "degree_centrality"})
	check(result["row_count"] == graph["node_count"], "Unexpected algorithm row count")
	check("degree_centrality" in result["statistics"], "Degree centrality was not reported")
	with tempfile.TemporaryDirectory() as temp_dir:
		file_name = Path(temp_dir) / "statistics.csv"
		result_path = client.call_tool("export_statistics_data", {"file_name": str(file_name)})
		check(result_path == str(file_name), "export_statistics_data returned an unexpected path")
		with file_name.open(encoding="utf-8", newline="") as csv_file:
			statistics_rows = list(csv.reader(csv_file))
		check(statistics_rows[0][:3] == ["iri", "label", "type"], "Unexpected statistics CSV header")
		check(any(row[0] == PERSON_IRI for row in statistics_rows[1:]), "Statistics CSV omitted Wirth")
	zoom = client.call_tool("wg_info")
	check(zoom["semantic_zoom_available"] is True and zoom["semantic_zoom_level"] == 1, "Semantic zoom should be available after the algorithm")
	view = client.call_tool("wg_set_view", {"selected_nodes": [], "semantic_zoom": 4, "viewport": "reset"})
	check(view["selected_nodes"] == [] and view["semantic_zoom_level"] == 4, "Could not clear selection or set semantic zoom")
	client.call_tool("wg_set_view", {"semantic_zoom": 1})
	info = client.call_tool("statistics_info")
	check(all(info[key] == result[key] for key in ("row_count", "statistics")), "statistics_info does not match algorithm metadata")
	check(any("get_statistics_data" in suggestion for suggestion in result["suggestions"]), "Missing statistics suggestion")
	values = client.call_tool("get_statistics_data", {
		"statistic": "degree_centrality",
		"order": "highest",
		"limit": graph["node_count"],
	})
	check(values["total_rows"] == graph["node_count"], "Unexpected number of degree centrality values")
	check(any(item["iri"] == PERSON_IRI for item in values["values"]), "Unexpected algorithm values")
	reset = client.call_tool("wg_reset_statistics")
	check(reset["node_count"] == graph["node_count"], "Resetting statistics changed the working graph")
	result = client.call_tool("wg_run_algorithm", {"algorithm": "degree_centrality"})
	check(result["row_count"] == graph["node_count"], "Could not rerun algorithm after reset")
	graph = client.call_tool("wg_clean")
	check(graph["node_count"] == 0 and graph["edge_count"] == 0, "Working graph was not cleared")
	typed = client.call_tool("wg_add_type_instances", {
		"type_name": "dbo:ProgrammingLanguage",
		"filters": [{"attribute": "rdfs:label", "operator": "Equals", "value": "Rust"}],
	})
	check(typed["node_count"] > 0, "Expected filtered ProgrammingLanguage instances in working graph")
	check(any(item["iri"] == "dbo:ProgrammingLanguage" for item in typed["types"]), "ProgrammingLanguage type missing from added graph")
	typed_nodes = client.call_tool("wg_get_nodes", {"type_iri": "dbo:ProgrammingLanguage", "limit": 1})
	removed = client.call_tool("wg_remove_nodes", {"nodes_to_remove": [typed_nodes["nodes"][0]["iri"]]})
	check(removed == 1, "Could not remove Rust from the working graph")
	client.call_tool("wg_add_nodes", {"nodes": [PERSON_IRI, "dbr:AgentSpeak"]})
	removed = client.call_tool("wg_remove_unconnected", {"nodes": [PERSON_IRI]})
	check(removed > 0, "Expected disconnected working graph nodes to be removed")
	graph = client.call_tool("wg_clean")
	check(graph["node_count"] == 0, "Could not clear filtered type instances from working graph")


def test_statistics_tools(client):
	graph = client.call_tool("wg_clean")
	check(graph["node_count"] == 0, "Expected an empty working graph before statistics test")
	graph = client.call_tool("wg_add_type_instances", {"type_name": "dbo:ProgrammingLanguage"})
	check(graph["node_count"] > 0, "Expected all ProgrammingLanguage instances in the working graph")
	check(any(item["iri"] == "dbo:ProgrammingLanguage" for item in graph["types"]), "ProgrammingLanguage type missing from working graph")
	influenced_by = next((item for item in graph["predicates"] if item["iri"] == "dbo:influencedBy"), None)
	check(influenced_by is not None and influenced_by["count"] > 0, "Expected influencedBy edges in the working graph")
	hidden_predicates = [item["iri"] for item in graph["predicates"] if item["iri"] != "dbo:influencedBy"]
	graph = client.call_tool("wg_set_hidden_predicates", {"hidden_predicates": hidden_predicates})
	check(graph["visible_edge_count"] == influenced_by["count"], "Expected only influencedBy edges to remain visible")
	result = client.call_tool("wg_run_algorithm", {"algorithm": "betweenness_centrality"})
	check(result["row_count"] == graph["node_count"], "Unexpected betweenness centrality row count")
	check("betweenness_centrality" in result["statistics"], "Betweenness centrality was not reported")
	info = client.call_tool("statistics_info")
	check(all(info[key] == result[key] for key in ("row_count", "statistics")), "statistics_info does not match betweenness algorithm metadata")
	values = client.call_tool("get_statistics_data", {
		"statistic": "betweenness_centrality",
		"order": "highest",
		"limit": 5,
	})
	check(values["total_rows"] == graph["node_count"], "Unexpected total betweenness rows")
	check(values["returned_rows"] == min(5, graph["node_count"]), "Expected at most five highest values")
	check(len(values["values"]) == min(5, graph["node_count"]), "Unexpected number of highest values")
	check(
		all(left["value"] >= right["value"] for left, right in zip(values["values"], values["values"][1:])),
		"Betweenness values are not sorted highest first",
	)
	clustering = client.call_tool("wg_run_algorithm", {"algorithm": "clustering_louvain"})
	check(clustering["clustering"] is not None, "Louvain clustering metadata is missing")
	cluster_info = client.call_tool("get_clustering_info", {
		"clustering_algorithm": "clustering_louvain",
		"limit": 10,
	})
	check(cluster_info["node_count"] == graph["node_count"] and cluster_info["cluster_count"] > 0, "Unexpected Louvain cluster summary")
	check(cluster_info["returned_clusters"] == len(cluster_info["clusters"]), "Cluster summary returned an inconsistent page")
	members = client.call_tool("get_cluster_members", {
		"clustering_algorithm": "clustering_louvain",
		"nodes": ["dbr:Active_Oberon", "dbr:MissingNode"],
	})
	check(members["total_rows"] == 1 and members["members"][0]["iri"] == "dbr:Active_Oberon", "Cluster member filtering failed")
	check(members["missing_nodes"] == ["dbr:MissingNode"], "Missing cluster member was not reported")
	graph = client.call_tool("wg_clean")
	check(graph["node_count"] == 0 and graph["edge_count"] == 0, "Statistics test left the working graph populated")


def test_node_tools(client):
	info = client.call_tool("get_node_info", {"node_iris": [PERSON_IRI]})
	check(isinstance(info, list) and len(info) == 1, "Expected one node from get_node_info")
	check(info[0]["iri"] == PERSON_IRI, "Unexpected node from get_node_info")
	check(any(prop["value"] == PERSON_LABEL for prop in info[0]["properties"]), "Person label not found")
	check(any(ref["predicate"] == "dbo:designer" for ref in info[0]["reverse_references"]), "Designer reference not found")
	shown = client.call_tool("show_node", {"iri": PERSON_IRI})
	check(shown == PERSON_IRI, "Unexpected node from show_node")


def test_search_tool(client):
	results = client.call_tool("search", {"search_text": PERSON_LABEL, "max_result": 10})
	check(isinstance(results, list) and len(results) == 1, "Expected exactly one search result")
	check(results[0]["iri"] == PERSON_IRI, "Search did not return PERSON_IRI")
	check(results[0]["value"] == PERSON_LABEL, "Search did not return the matching person label")
	check(results[0]["kind"] == "literal" and results[0]["label"] == PERSON_LABEL, "Literal kind or node label is incorrect")
	check(results[0]["property_label"] and results[0]["type_labels"], "Literal IRI labels are missing")


def test_search_iri_categories(client):
	client.call_tool("reset_data")
	with tempfile.TemporaryDirectory() as temp_dir:
		file_name = Path(temp_dir) / "search.ttl"
		file_name.write_text(
			'@prefix ex: <http://example.org/> .\n'
			'@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n'
			'ex:123Type rdfs:label "Semantic class"@en .\n'
			'ex:123Predicate rdfs:label "Semantic predicate"@en .\n'
			'ex:123 a ex:123Type; rdfs:label "Semantic instance"@en; ex:123Predicate "123 literal" .\n'
			'ex:456 ex:123Predicate ex:789 .\n'
			'_:blank a ex:123Type; ex:123Predicate "123 blank" .\n',
			encoding="utf-8",
		)
		client.call_tool("load_data", {"file": str(file_name)})

	def search(**options):
		return client.call_tool("search", {"search_text": "123", "max_result": 100, **options})

	options = {"search_literals": False}
	types = search(**options, search_type_iris=True)
	check(types == [{"kind": "type_iri", "iri": "ex:123Type", "label": "Semantic class"}], "Type IRI or label is incorrect")
	predicates = search(**options, search_predicate_iris=True)
	check(predicates == [{"kind": "predicate_iri", "iri": "ex:123Predicate", "label": "Semantic predicate"}], "Predicate IRI or label is incorrect")
	instances = search(**options, search_instance_iris=True)
	instance = next((item for item in instances if item["iri"] == "ex:123"), None)
	check(instance is not None and instance["label"] == "Semantic instance", "Instance IRI or label is incorrect")
	check(instance["types"] == ["ex:123Type"] and instance["type_labels"] == [{"iri": "ex:123Type", "label": "Semantic class"}], "Instance type label is incorrect")
	check(all(item["kind"] == "instance_iri" and not item["iri"].startswith("_:") for item in instances), "Invalid instance result")
	for iri in ["ex:456", "ex:789"]:
		result = client.call_tool("search", {
			"search_text": iri, "max_result": 10, "search_literals": False, "search_instance_iris": True,
		})
		check(len(result) == 1 and result[0]["iri"] == iri, f"Untyped or referenced node missing: {iri}")
		check(result[0]["label"] == iri.split(":")[1] and result[0]["types"] == [], f"Unexpected fallback label or types for {iri}")
	check(client.call_tool("search", {"search_text": "_untyped", "max_result": 10, "search_literals": False, "search_type_iris": True}) == [], "Internal untyped marker is not a type IRI")
	literals = search()
	check(all(item["kind"] == "literal" for item in literals), "Default search must return only literals")
	literal = next(item for item in literals if item["iri"] == "ex:123")
	check(literal["property_label"] == "Semantic predicate" and literal["label"] == "Semantic instance", "Literal IRI labels are incorrect")
	all_options = {"search_type_iris": True, "search_predicate_iris": True, "search_instance_iris": True}
	mixed = search(**all_options)
	check({item["kind"] for item in mixed} == {"literal", "type_iri", "predicate_iri", "instance_iri"}, "Combined search omitted a category")
	limited = client.call_tool("search", {"search_text": "123", "max_result": 2, **all_options})
	check(limited == mixed[:2], "Global limit or stable ordering is incorrect")
	check(client.call_tool("search", {"search_text": "", "max_result": 10, **all_options}) == [], "Empty search must return no results")
	check(client.call_tool("search", {"search_text": "123", "max_result": 0, **all_options}) == [], "Zero limit must return no results")
	try:
		search(search_literals=False)
	except RuntimeError as error:
		check("Select at least one search category" in str(error), "Unexpected empty search scope error")
	else:
		raise RuntimeError("Expected an error when all search categories are disabled")


def test_type_instances(client):
	unfiltered = client.call_tool("show_type_instances", {"type_name": PERSON_TYPE, "filters": []})
	check(unfiltered["count"] > 1, "Expected multiple unfiltered persons")
	filtered = client.call_tool("show_type_instances", {
		"type_name": PERSON_TYPE,
		"filters": [{"attribute": "rdfs:label", "operator": "Equals", "value": PERSON_LABEL}],
	})
	check(filtered["count"] == 1, "Expected exactly one person with the requested label")
	view = client.call_tool("get_view_context")
	check(view["view"] == "table" and view["context"].get("selected_type") == PERSON_TYPE, "Unexpected selected table view")
	info = client.call_tool("type_instance_info")
	check(info["type_iri"] == PERSON_TYPE and info["row_count"] == filtered["count"], "Type instance info does not match the filtered table")
	check(info["total_row_count"] == unfiltered["count"], "Type instance info has an incorrect total row count")
	check(info["selected_node"] in (None, PERSON_IRI), "Type instance info returned an unexpected selected node")
	check(info["columns"][:2] == [{"name": "iri", "predicate": None}, {"name": "out/in", "predicate": None}], "Type instance info has unexpected base columns")
	rows = client.call_tool("get_type_instance_range", {"from": 0, "to": 10, "columns": ["label"]})
	check(rows["columns"] == ["iri", "label"], "Unexpected table columns")
	check(rows["rows"] == [[PERSON_IRI, PERSON_LABEL]], "Unexpected filtered table rows")
	file_name = (client.report.directory / "type_instances.csv").resolve()
	result = client.call_tool("type_instances_export", {"file_name": str(file_name)})
	check(result == str(file_name), "type_instances_export did not return the saved file path")
	with file_name.open(encoding="utf-8", newline="") as csv_file:
		csv_rows = list(csv.reader(csv_file))
	check(len(csv_rows) == filtered["count"] + 1, "CSV export did not include the filtered rows")
	check(csv_rows[0][0] == "iri", "Unexpected type instances CSV header")
	check(csv_rows[1][0] == PERSON_IRI and PERSON_LABEL in csv_rows[1], "Unexpected type instances CSV row")

	ranked = client.call_tool("show_type_instances", {
		"type_name": PERSON_TYPE,
		"degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 1}],
		"sort_by": {"kind": "degree", "direction": "in", "predicate": "dbo:designer", "order": "desc"},
	})
	check(ranked["count"] > 1, "Expected multiple persons with incoming designer references")
	rows = client.call_tool("get_type_instance_range", {"from": 0, "to": min(10, ranked["count"]), "columns": []})["rows"]
	infos = client.call_tool("get_node_info", {"node_iris": [row[0] for row in rows]})
	degrees_by_iri = {info["iri"]: sum(ref["predicate"] == "dbo:designer" for ref in info["reverse_references"]) for info in infos}
	degrees = [degrees_by_iri[row[0]] for row in rows]
	check(all(degree >= 1 for degree in degrees), "Degree filter returned a person without a designer reference")
	check(degrees == sorted(degrees, reverse=True), "Persons are not sorted by incoming designer degree")

	filtered = client.call_tool("show_type_instances", {
		"type_name": PERSON_TYPE,
		"filters": [{"attribute": "rdfs:label", "operator": "Contains", "value": "a"}],
		"sort_by": {"kind": "property", "predicate": "rdfs:label", "order": "asc"},
	})
	check(filtered["count"] > 1, "Expected multiple persons matching the label filter")
	rows = client.call_tool("get_type_instance_range", {"from": 0, "to": min(10, filtered["count"]), "columns": ["label"]})["rows"]
	labels = [row[1] for row in rows]
	check(labels == sorted(labels), "Persons are not sorted by label")
	client.call_tool("show_type_instances", {
		"type_name": PERSON_TYPE,
		"filters": [{"attribute": "rdfs:label", "operator": "Equals", "value": PERSON_LABEL}],
	})
	value_statistics = client.call_tool("type_instances_value_statistics", {"data_property": "rdfs:label"})
	check(value_statistics["count"] == 1 and value_statistics["missing"] == 0, "Unexpected label value statistics")
	check(any(item["value"] == PERSON_LABEL and item["count"] == 1 for item in value_statistics["most_frequent_values"]), "Value statistics omitted the selected label")


def test_visual_query(client):
	language_type = "dbo:ProgrammingLanguage"
	label_predicate = "rdfs:label"
	person_column = {
		"predicate": label_predicate,
		"type": PERSON_TYPE,
		"aggregation": None,
		"table_idx": 0,
	}
	language_column = {
		"predicate": label_predicate,
		"type": language_type,
		"aggregation": None,
		"table_idx": 1,
	}
	query_result = client.call_tool("query_run", {
		"query": {
			"type_iri": PERSON_TYPE,
			"visible_predicates": [label_predicate],
			"predicate_filters": [{
				"predicate_iri": label_predicate,
				"filter_type": "Equals",
				"filter_value": PERSON_LABEL,
			}],
			"references": [{
				"predicate": "dbo:designer",
				"is_outgoing": False,
				"table_query": {
					"type_iri": language_type,
					"visible_predicates": [label_predicate],
				},
			}],
		},
	})
	check(query_result["row_count"] == 7, "Expected seven languages designed by Niklaus Wirth")
	check(query_result["columns"] == [person_column, language_column], "Unexpected Visual Query columns")

	info = client.call_tool("query_info")
	check(info["row_count"] == query_result["row_count"], "query_info returned an unexpected row count")
	check(info["columns"] == query_result["columns"], "query_info returned unexpected selected columns")
	check(info["query"]["type_iri"] == PERSON_TYPE, "query_info returned an unexpected query root")

	page = client.call_tool("query_get_range", {"from": 0, "to": 100, "columns": []})
	check(len(page["rows"]) == query_result["row_count"], "Unexpected number of Visual Query rows")
	check(person_column in page["columns"] and language_column in page["columns"], "All-column range omitted selected columns")
	person_label_index = page["columns"].index(person_column)
	language_label_index = page["columns"].index(language_column)
	check(all(row[person_label_index] == PERSON_LABEL for row in page["rows"]), "Person filter did not match Niklaus Wirth")
	language_labels = [row[language_label_index] for row in page["rows"]]
	check(all(language_labels), "A language label was missing from the result")
	check(len(set(language_labels)) == 7, "Expected seven distinct designed languages")
	selected_page = client.call_tool("query_get_range", {
		"from": 0,
		"to": 1,
		"columns": [person_column],
	})
	check(selected_page["columns"] == [person_column], "Structured column selection was not respected")

	with tempfile.TemporaryDirectory() as temp_dir:
		file_name = Path(temp_dir) / "visual_query.csv"
		csv_result = client.call_tool("query_export", {"file_name": str(file_name)})
		check(csv_result == str(file_name), "query_export did not return the saved file path")
		with file_name.open(encoding="utf-8", newline="") as csv_file:
			csv_rows = list(csv.reader(csv_file))
		check(len(csv_rows[0]) == 2 and csv_rows[0][0] == csv_rows[0][1], "Unexpected Visual Query CSV headers")
		check(len(csv_rows[0]) == len(info["columns"]), "CSV columns differ from Visual Query column metadata")
		check(len(csv_rows) == query_result["row_count"] + 1, "CSV export did not include every query row")
		check(all(row[0] == PERSON_LABEL for row in csv_rows[1:]), "CSV export omitted the filtered person")

	person_info = client.call_tool("get_node_info", {"node_iris": [PERSON_IRI]})[0]
	designed_iris = [reference["node_iri"] for reference in person_info["reverse_references"] if reference["predicate"] == "dbo:designer"]
	designed = client.call_tool("get_node_info", {"node_iris": designed_iris})
	expected = []
	for node in designed:
		degree = sum(reference["predicate"] == "dbo:influencedBy" for reference in node["references"])
		labels = [prop["value"] for prop in node["properties"] if prop["predicate"] == label_predicate]
		if language_type in node["types"] and degree >= 2 and labels:
			expected.append((degree, labels[0]))
	check(expected, "Expected designed languages with at least two influences")
	expected.sort(key=lambda item: (-item[0], item[1]))
	degree_query = {
		"type_iri": PERSON_TYPE,
		"visible_predicates": [label_predicate],
		"predicate_filters": [{"predicate_iri": label_predicate, "filter_type": "Equals", "filter_value": PERSON_LABEL}],
		"degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 1}],
		"references": [{"predicate": "dbo:designer", "is_outgoing": False, "table_query": {
			"type_iri": language_type,
			"visible_predicates": [label_predicate],
			"degree_filters": [{"direction": "out", "predicate": "dbo:influencedBy", "operator": "gte", "value": 2}],
			"sorting": [{"kind": "degree", "direction": "out", "predicate": "dbo:influencedBy", "order": "desc"}, [label_predicate, True]],
		}}],
	}
	degree_result = client.call_tool("query_run", {"query": degree_query})
	check(degree_result["row_count"] == len(expected), "Unexpected number of degree-filtered languages")
	degree_info = client.call_tool("query_info")["query"]
	check(degree_info["degree_filters"] == degree_query["degree_filters"], "Root degree filters did not round-trip")
	check(degree_info["references"][0]["table_query"]["sorting"] == degree_query["references"][0]["table_query"]["sorting"], "Degree sorting did not round-trip")
	degree_rows = client.call_tool("query_get_range", {"from": 0, "to": degree_result["row_count"]})["rows"]
	check([row[1] for row in degree_rows] == [label for _, label in expected], "Degree-filtered languages are not correctly sorted")

	typing_query = {"type_iri": "dbo:Typing", "visible_predicates": [label_predicate], "show_iri": True,
		"references": [{"predicate": "dbp:typing", "is_outgoing": False, "table_query": {
			"type_iri": language_type, "visible_predicates": [label_predicate], "show_iri": True}}]}
	aggregation = {
		"group_by": [{"table_idx": 0, "predicate": "@id"}, {"table_idx": 0, "predicate": label_predicate}],
		"aggregates": [{"operation": "count_rows"}, {"operation": "count_distinct", "column": {"table_idx": 1, "predicate": "@id"}}],
		"having": [{"aggregate_index": 0, "operator": "gte", "value": "2"}],
		"sorting": [{"column": 2, "order": "desc"}, {"column": 0, "order": "asc"}],
	}
	base = client.call_tool("query_run", {"query": typing_query})
	check(base["row_count"] > 0 and base["aggregation_result"] is None, "Expected joined rows without aggregation")
	expected = {}
	for offset in range(0, base["row_count"], 100):
		joined = client.call_tool("query_get_range", {"from": offset, "to": offset + 100})
		for typing_iri, typing_label, language_iri, _ in joined["rows"]:
			count, languages = expected.setdefault((typing_iri, typing_label), [0, set()])
			expected[(typing_iri, typing_label)][0] = count + 1
			languages.add(language_iri)
	for tool, args in [("query_get_range", {"from": 0, "to": 1, "use_aggregation_result": True}),
			("query_export", {"file_name": "unused.csv", "use_aggregation_result": True})]:
		try:
			client.call_tool(tool, args)
		except RuntimeError as error:
			check("aggregation result" in str(error), f"Unexpected missing aggregation error: {error}")
		else:
			raise RuntimeError(f"{tool} should reject a missing aggregation")
	layout = client.call_tool("query_run_aggregate", aggregation)
	check(layout["row_count"] > 1, "Expected multiple typing categories")
	check(client.call_tool("query_info")["aggregation_result"] == layout, "query_info omitted grouped layout")
	page = client.call_tool("query_get_range", {"from": 0, "to": 100, "use_aggregation_result": True})
	check(page["aggregation_columns"] == layout["columns"] and not page["columns"], "Unexpected grouped columns")
	counts = [int(row[2]) for row in page["rows"]]
	check(counts == sorted(counts, reverse=True) and min(counts) >= 2, "HAVING or grouped sort failed")
	expected_rows = [[iri, label, str(count), str(len(languages))]
		for (iri, label), (count, languages) in expected.items() if count >= 2]
	expected_rows.sort(key=lambda row: (-int(row[2]), row[0]))
	check(page["rows"] == expected_rows, "Grouped counts or ordering differ from joined rows")
	with tempfile.TemporaryDirectory() as temp_dir:
		file_name = Path(temp_dir) / "aggregated_visual_query.csv"
		client.call_tool("query_export", {"file_name": str(file_name), "use_aggregation_result": True})
		with file_name.open(encoding="utf-8", newline="") as csv_file:
			csv_rows = list(csv.reader(csv_file))
		check(csv_rows[1:] == page["rows"], "Grouped CSV differs from grouped range")
	try:
		client.call_tool("query_run_aggregate", {"aggregates": [{"operation": "count_rows"}], "sorting": [{"column": 9, "order": "asc"}]})
	except RuntimeError:
		pass
	else:
		raise RuntimeError("Invalid grouped sort should fail")
	check(client.call_tool("query_info")["aggregation_result"] == layout, "Failed aggregation replaced previous result")
	combined = client.call_tool("query_run", {"query": typing_query, "aggregation": aggregation})
	check(combined["aggregation_result"] == layout, "Inline aggregation differs from second-step aggregation")
	check(client.call_tool("query_get_range", {"from": 0, "to": 100, "use_aggregation_result": True})["rows"] == page["rows"], "Inline grouped rows differ")
	check(client.call_tool("query_get_range", {"from": 0, "to": 1})["rows"], "Joined rows unavailable after grouping")

	reset = client.call_tool("query_reset")
	check("reset" in reset.lower(), "query_reset did not confirm the reset")


def run_tool_tests(client, dataset):
	test_cases = [
		(test_data_tools, (dataset,)),
		(test_importing_files, (dataset,)),
		(test_project_storage, (dataset,)),
		(test_shortest_type_paths, ()),
		(test_get_prefixes, ()),
		(test_node_tools, ()),
		(test_search_tool, ()),
		(test_working_graph_tools, ()),
		(test_statistics_tools, ()),
		(test_type_instances, ()),
		(test_visual_query, ()),
		(test_search_iri_categories, ()),
	]
	for test_function, arguments in test_cases:
		with client.report.chapter(test_function.__name__):
			test_function(client, *arguments)
	available_tools = {tool["name"] for tool in client.report.tools}
	missing_tools = sorted(available_tools - client.called_tools)
	check(not missing_tools, f"MCP tools were listed but never called: {', '.join(missing_tools)}")


def main():
	parser = argparse.ArgumentParser(description="Test RDFGlance MCP over stdio")
	parser.add_argument("--executable", type=Path, default=ROOT / "target/debug/rdf-glance-mcp.exe")
	parser.add_argument("--dataset", type=Path, default=ROOT / "sample-rdf-data/programming_languages.ttl")
	parser.add_argument("--timeout", type=float, default=60, help="Timeout in seconds")
	parser.add_argument("--keep-open", action="store_true", help="Wait until the RDFGlance window is closed")
	args = parser.parse_args()
	if args.timeout <= 0:
		parser.error("--timeout must be positive")
	if not args.executable.is_file():
		parser.error(
			f'Executable {args.executable} is not found. '
			'Perhaps you need to run "cargo build --package rdf-glance-desktop-mcp" first'
		)
	if not args.dataset.is_file():
		parser.error(f"Dataset not found: {args.dataset}")

	report = HtmlReport(ROOT / "target/mcp-test-report")
	process = None
	try:
		process = subprocess.Popen(
			[str(args.executable.resolve()), "--transport", "stdio", str(args.dataset.resolve())],
			stdin=subprocess.PIPE,
			stdout=subprocess.PIPE,
			text=True,
			encoding="utf-8",
			bufsize=1,
			cwd=ROOT,
		)
		client = StdioClient(process, args.timeout, report)
		initialize(client)
		list_tools(client)
		wait_for_dataset(client, args.timeout)
		run_tool_tests(client, args.dataset)
		report.status = "Passed"
		report.write()
		if args.keep_open:
			process.wait()
	except BaseException as error:
		report.status = f"Failed: {error}"
		raise
	finally:
		report.write()
		if process is not None:
			if process.poll() is None:
				process.terminate()
			try:
				process.wait(timeout=5)
			except subprocess.TimeoutExpired:
				process.kill()
				process.wait()
			process.stdin.close()
			process.stdout.close()


if __name__ == "__main__":
	try:
		main()
	except (OSError, EOFError, RuntimeError, TimeoutError, ValueError) as error:
		print(f"MCP test failed: {error}", file=sys.stderr)
		sys.exit(1)
