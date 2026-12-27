#!/usr/bin/python3
"""info_plist.py <template> <brand.toml> <output>   Fill in the app's Info.plist."""
import plistlib
import re
import sys


def read_brand(path):
    """brand.toml holds only lines of the form: key = "value"   # comment"""
    with open(path, encoding="utf-8") as file:
        return dict(re.findall(r'^(\w+)\s*=\s*"([^"]*)"', file.read(), re.MULTILINE))


def fill(value, brand):
    if isinstance(value, str):
        return re.sub(r"\{\{(\w+)\}\}", lambda match: brand[match[1]], value)
    if isinstance(value, list):
        return [fill(item, brand) for item in value]
    if isinstance(value, dict):
        return {key: fill(item, brand) for key, item in value.items()}
    return value


def main():
    template, brand, output = sys.argv[1:]
    with open(template, "rb") as file:
        plist = plistlib.load(file)
    with open(output, "wb") as file:
        plistlib.dump(fill(plist, read_brand(brand)), file)


if __name__ == "__main__":
    main()
