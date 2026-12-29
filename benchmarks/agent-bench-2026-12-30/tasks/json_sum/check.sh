#!/bin/sh
test -f result.json && python3 -c "import json;assert json.load(open('result.json'))==6"
