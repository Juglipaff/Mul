"""Check documented language contracts and observable release behavior."""

from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

from fuzz_campaigns import PROJECT, load_workflow


REFERENCE = (PROJECT / "LANGUAGE.md").read_text()


def section(title):
    heading = re.search(r"^(#+) .*?" + title + r".*$", REFERENCE, re.M | re.I)
    if not heading:
        raise AssertionError(f"missing section {title}")
    return re.split(r"^#{1," + str(len(heading[1])) + r"} ", REFERENCE[heading.end():],
                    maxsplit=1, flags=re.M)[0]


def prose(text):
    return " ".join(text.lower().replace(chr(96), "").replace("*", "").split())


def grammar():
    block = section(r"grammar \(ebnf\)")
    starts = list(re.finditer(r"^(\w+)\s*=\s*", block, re.M))
    rules = {}
    for i, start in enumerate(starts):
        end = starts[i+1].start() if i+1 < len(starts) else len(block)
        body = block[start.end():end].split(";", 1)[0]
        rules[start[1]] = " ".join(body.split())
    return rules


def guides(pattern):
    for path in PROJECT.glob("*.md"):
        text = path.read_text()
        if re.search(pattern, text.partition("\n")[0], re.I):
            yield path, prose(text)


def jobs():
    return load_workflow(PROJECT / ".github/workflows/release-please.yml")["jobs"]


class Reference(unittest.TestCase):
    def integration_targets_are_flat_and_descriptively_named(self):
        root = PROJECT / "tests"
        targets = list(root.glob("*.rs"))
        self.assertTrue(targets)
        for path in root.rglob("*.rs"):
            relative = path.relative_to(root)
            if relative.parts[0] in {"fixtures", "common"}:
                continue
            with self.subTest(path=relative):
                self.assertEqual(path.parent, root)
                self.assertRegex(path.stem, r"^[a-z][a-z0-9]*(?:_[a-z0-9]+)*$")
                self.assertNotRegex(path.stem, r"(?:^|_)[mf]\d+[a-z]?(?:_|$)")

    def public_guides_link_only_to_published_local_documents(self):
        published = {PROJECT / line[2:] for line in (PROJECT / ".gitignore").read_text().splitlines()
                     if line.startswith("!/") and line.endswith(".md")}
        for folder in ("tests", "benches", "examples", "src", ".github"):
            published.update((PROJECT / folder).rglob("*.md"))
        self.assertIn(PROJECT / "README.md", published)
        for path in published:
            text = path.read_text()
            for link in re.findall(r"\]\(<?([^)\s#>]+\.md)(?=[#)>\s])", text):
                if "://" in link:
                    continue
                with self.subTest(path=path, link=link):
                    self.assertIn((path.parent / link).resolve(), published)

    def public_names_and_prose_use_functional_labels(self):
        label = re.compile(r"(?<![a-zA-Z0-9])[MF]\d+(?:\.\d+)*[a-z]?(?![a-zA-Z0-9])")
        files = [PROJECT / name for name in ("README.md", "LANGUAGE.md", "BENCHMARKS.md", "SECURITY.md")]
        for folder in ("tests", "benches", "examples", "scripts", "src", ".github"):
            for path in (PROJECT / folder).rglob("*"):
                if path.is_dir() or path.suffix in {".rs", ".md", ".py", ".mul", ".sol", ".cjs", ".yml"}:
                    self.assertNotRegex(path.name, label, str(path))
                    if path.is_file():
                        files.append(path)
        for path in files:
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if path.suffix != ".md":
                    marker = "#" if path.suffix in {".py", ".yml"} else "//"
                    line = line.partition(marker)[2]
                self.assertNotRegex(line, label, f"{path}:{number}")

    def concepts(self, text, *patterns):
        for pattern in patterns:
            with self.subTest(concept=pattern):
                self.assertRegex(text, pattern)

    def grammar_alternatives(self):
        rules = grammar()
        for name in rules["primary"].split("|"):
            yield rules.get(name.strip(), name.strip())

    def grammar_describes_unary_scalar_casts(self):
        self.assertIn('scalarType "(" expr ")"', list(self.grammar_alternatives()))
        self.assertCountEqual(re.findall(r'"(\w+)"', grammar()["scalarType"]),
                              ["uint", "sint", "bool", "address", "bytes"])

    def empty_constructor_requires_dynamic_outer_dimension(self):
        rules = grammar()
        constructor = rules["emptyArrayLit"]
        self.assertIn(constructor, list(self.grammar_alternatives()))
        for token in re.findall(r"\b\w+\b", constructor):
            if token in rules and token not in ("scalarType", "qualIdent", "arraySuffix"):
                constructor = re.sub(r"\b" + token + r"\b", rules[token], constructor)
        self.assertRegex(constructor, r'(?:\{ arraySuffix \}|type) (?:")\[(?:" ")?\]" "\(" "\)"$')
        self.assertIn("scalarType", constructor)
        self.assertIn("qualIdent", constructor)

    def hashing_explains_evaluation_and_output(self):
        text = prose(section("hashing"))
        self.concepts(text, r"keccak.?256", r"32[ -]byte", r"compile[ -]?time|constant fold",
                      r"runtime|run time", r"evaluat", r"raw|unframed|without.{0,30}prefix",
                      r"length.{0,12}prefix|fram", r"halt", r"uint\(")
        self.assertNotIn("uses multicall4 sha3.", text)

    def limits_explain_depth_and_expansion(self):
        text = prose(REFERENCE)
        for subject, limit, explanation in [
            (r"pars\w*|syntax", "64", r"nest|depth|height"),
            (r"import", "64", r"chain|active|nested|depth"),
            (r"abi", "64", r"array|tuple|struct"),
            (r"signature", r"16[,_ ]?384", r"node"),
            (r"compilation|whole program", r"524[,_ ]?288", r"node"),
        ]:
            with self.subTest(subject=subject, limit=limit):
                contexts = [text[max(0, m.start()-115):m.end()+115]
                            for m in re.finditer(r"\b" + limit + r"\b", text)]
                self.assertTrue(any(re.search(subject, s) and re.search(explanation, s)
                                    for s in contexts), f"missing {subject} limit {limit} and counting rule")

    def compilation_limits_are_distinct_from_input_budgets_and_gas(self):
        text = prose(section(r"(?:compiler|compilation|implementation|resource) limits"))
        self.concepts(text, r"diagnostic|error|reject", r"gas", r"--max-source-files",
                      r"--max-source-bytes", r"fixed|non.configurable|cannot.{0,25}(?:rais|chang|configur)",
                      r"expand|expansion", r"repeated|occurrence|each use|per use")

    def current_call_and_snapshot_instructions(self):
        self.concepts(prose(section("calling convention")), "left to right", "declaration order",
                      "shared argument slots", "continuation", "frame", "halt", "revert")
        guide = (PROJECT / "tests/README.md").read_text()
        self.concepts(prose(guide), "lowercase hexadecimal", "newline", "without a 0x prefix",
                      "cargo test --locked", "bytecode_snapshots", "--bless")
        for link in re.findall(r"\]\(([^)#]+)(?:#[^)]*)?\)", guide):
            if "://" not in link:
                self.assertTrue((PROJECT / "tests" / link).exists(), link)
        for path, text in guides(r"implementation plan"):
            with self.subTest(document=path.name):
                self.assertIn("language.md", text)
                self.assertIn("tests/readme.md", text)
                self.assertRegex(text[:1000], r"historical|archiv|superseded|original plan")

    def historical_guidance_is_distinguished_from_current_results(self):
        for path, text in guides(r"repository audit|optimization audit archive"):
            with self.subTest(document=path.name):
                self.assertRegex(text[:800], r"historical|archiv|superseded")
                self.assertRegex(text[:800], r"candidate|current results|current measurements|baseline")

    def release_guidance_matches_publication_order(self):
        for path, text in guides(r"releasing\b|release (?:guide|checklist|procedure)"):
            with self.subTest(document=path.name):
                self.assertNotIn("users of the private repository", text)
                self.concepts(text, "release please|release-please", "release (?:pr|pull request)",
                              "github release", "tag", "validat", "fuzz", "linux", "benchmark",
                              r"fail.{0,180}(?:remain|already|still|exist|preserv|retain)",
                              r"fail.{0,200}(?:skip|block|no |not |without|prevent)",
                              r"tests/snapshots/answer\.hex")
                self.assertRegex(text, r"(?:github release|tag).{0,140}before.{0,100}(?:validat|checks|fuzz)"
                                 r"|(?:validat|checks|fuzz).{0,100}after.{0,140}(?:github release|tag)")
                for path_in_text in re.findall(r"\btests/[\w./-]+\.hex\b", text):
                    self.assertTrue((PROJECT / path_in_text).is_file(), path_in_text)

    def only_successful_checks_allow_asset_publication(self):
        workflow = jobs()
        publish = workflow["publish"]
        self.assertCountEqual(publish["needs"], ["release-please", "validate", "fuzz"])
        for name in ("validate", "fuzz", "publish"):
            job = workflow[name]
            self.assertFalse(job.get("continue-on-error", False))
            self.assertEqual(job["if"], "needs.release-please.outputs.release_created == 'true'")
            self.assertFalse(any(step.get("continue-on-error") for step in job.get("steps", [])))
        for name in ("validate", "fuzz"):
            self.assertEqual(workflow[name]["needs"], "release-please")
            self.assertEqual(workflow[name]["with"]["release_tag"], publish["env"]["TAG"])
        self.assertEqual(publish["env"]["TAG"], "${{ needs.release-please.outputs.tag_name }}")
        commands = [s.get("run", "") for s in publish["steps"]]
        build, = [i for i, cmd in enumerate(commands) if "cargo build" in cmd]
        upload, = [i for i, cmd in enumerate(commands) if "gh release upload" in cmd]
        self.assertLess(build, upload)
        self.assertFalse(any("gh release delete" in cmd or "git tag -d" in cmd for cmd in commands))

    def upload(self, tag, status):
        steps = jobs()["publish"]["steps"]
        step, = [s for s in steps if "gh release upload" in s.get("run", "")]
        artifact = "mulc-linux-x86_64.tar.gz"
        self.assertTrue(any("tar " in s.get("run", "") and artifact in s["run"] for s in steps))
        stub = 'gh() { printf "%s\\n" "$@"; return "$STATUS"; }\n'
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory) / artifact).write_bytes(b"binary fixture")
            result = subprocess.run(["/bin/bash", "-eo", "pipefail", "-c", stub + step["run"]],
                                    cwd=directory, env={"TAG": tag, "STATUS": str(status), "PATH": directory},
                                    text=True, capture_output=True)
        self.assertEqual(result.stdout.splitlines(), ["release", "upload", tag, artifact])
        self.assertEqual(result.returncode == 0, status == 0, result.stderr)

    def asset_target(self, tag):
        self.upload(tag, 0)

    def upload_failure_is_visible(self):
        self.upload("v1.2.3", 17)


if __name__ == "__main__":
    scenario, *args = sys.argv[1:]
    case = Reference(scenario)
    method = getattr(case, scenario)
    setattr(case, scenario, lambda: method(*args))
    result = unittest.TextTestRunner().run(unittest.TestSuite([case]))
    sys.exit(0 if result.wasSuccessful() else 1)
