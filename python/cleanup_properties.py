import argparse
from pathlib import Path

from rdflib import Graph, Literal, URIRef


PROPERTIES_TO_REMOVE = ["voc:wikidataLink", "voc:image"]


def remove_properties(graph: Graph) -> int:
	namespaces = dict(graph.namespaces())
	removed = 0

	for property_name in PROPERTIES_TO_REMOVE:
		prefix, separator, local_name = property_name.partition(":")
		if not separator or prefix not in namespaces:
			raise ValueError(f"Unknown or invalid property prefix in {property_name!r}")

		predicate = URIRef(f"{namespaces[prefix]}{local_name}")
		triples = list(graph.triples((None, predicate, None)))
		for triple in triples:
			graph.remove(triple)
		removed += len(triples)

	return removed


def remove_duplicate_english_literals(graph: Graph) -> int:
	removed = 0

	for subject, predicate, value in list(graph):
		if not isinstance(value, Literal) or value.language is None:
			continue
		if value.language.lower() != "en":
			continue

		untagged_value = Literal(str(value))
		if (subject, predicate, untagged_value) in graph:
			graph.remove((subject, predicate, value))
			removed += 1

	return removed


def main() -> None:
	parser = argparse.ArgumentParser(
		description="Remove configured properties and duplicate English literals from Turtle."
	)
	parser.add_argument("input", type=Path, help="Input Turtle file")
	parser.add_argument("output", type=Path, help="Cleaned output Turtle file")
	args = parser.parse_args()

	graph = Graph()
	graph.parse(args.input, format="turtle")

	try:
		removed_properties = remove_properties(graph)
	except ValueError as error:
		parser.error(str(error))

	removed_english_literals = remove_duplicate_english_literals(graph)
	graph.serialize(destination=args.output, format="turtle")
	print(
		f"Removed {removed_properties} property triples and "
		f"{removed_english_literals} duplicate English literals; wrote {args.output}"
	)


if __name__ == "__main__":
	main()