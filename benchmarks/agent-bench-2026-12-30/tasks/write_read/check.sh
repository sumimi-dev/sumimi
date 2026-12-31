#!/bin/sh
test -f hello.txt && [ "$(cat hello.txt)" = "hello bench" ]
