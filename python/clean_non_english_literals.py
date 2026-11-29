import argparse
from pathlib import Path

from rdflib import Graph, Literal


def is_non_english_literal(term: object) -> bool:
    return (
        isinstance(term, Literal)
        and term.language is not None
        and term.language != "en"
    )


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Remove non-English language-tagged literals from a Turtle file."
    )
    parser.add_argument("input", type=Path, help="Input Turtle file")
    input_path = parser.parse_args().input
    output_path = input_path.with_name(f"{input_path.stem}_eng.ttl")

    graph = Graph()
    graph.parse(input_path, format="turtle")

    triples_to_remove = [
        triple
        for triple in graph
        if any(is_non_english_literal(term) for term in triple)
    ]
    for triple in triples_to_remove:
        graph.remove(triple)

    graph.serialize(destination=output_path, format="turtle")
    print(f"Removed {len(triples_to_remove)} triples; wrote {output_path}")


if __name__ == "__main__":
    main()