#!/bin/sh
test -f todos.txt && grep -q "TODO" todos.txt && [ "$(grep -c TODO todos.txt)" = "2" ]
