#!/bin/sh
test -f answer.txt && [ "$(cat answer.txt | tr -d ' \n')" = "100" ]
