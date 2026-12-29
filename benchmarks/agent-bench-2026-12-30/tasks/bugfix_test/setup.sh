cat > calc.py <<'EOF'
def add(a, b):
    return a - b
EOF
cat > test_calc.py <<'EOF'
from calc import add
assert add(1, 2) == 3, "add is broken"
print("OK")
EOF
