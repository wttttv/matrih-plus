"""Compare the instrumented APK's XPath selectors with offline screen cases."""
import argparse
import json
from pathlib import Path
import subprocess
from zipfile import ZipFile


def xpath(expression, xml):
    return subprocess.check_output(
        ["xmllint", "--xpath", expression, "-"], input=xml.encode()
    ).decode().strip()


def verify(apk, cases):
    with ZipFile(apk) as bundle:
        locales = json.loads(bundle.read("assets/feed_selectors.json"))
    reference = json.loads(cases.read_text())
    for lang, selectors in reference["selectors_by_language"].items():
        for key, value in selectors.items():
            if key == "labels":
                assert value.items() <= locales[lang][key].items()
            else:
                assert value == locales[lang][key]
    for case in reference["xml_cases"]:
        selector = locales[case["language"]][case["selector"]]
        if case["selector"] == "available_tiles":
            selector = f"({selector})[1]"
        xml = case["xml"]
        count = int(xpath(f"count({selector})", xml))
        actual = [
            xpath(f"string(({selector})[{i}]/@test_id)", xml)
            for i in range(1, count + 1)
        ]
        assert actual == case["expected"], (case["case"], actual, case["expected"])
    print(f'{len(reference["xml_cases"])} screen cases passed')


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("cases", type=Path)
    args = parser.parse_args()
    verify(args.apk, args.cases)
