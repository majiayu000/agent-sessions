"""Union an older descriptor text proto into a newer one.

Definitions removed upstream (whole messages/enums, fields, enum values) are retained from the
older descriptor so older stores keep decoding; a number reused with a different definition aborts.
usage: python3 -I merge.py old.txt new.txt > merged.txt
"""
import sys


def parse(text, label):
    lines = text.split("\n")
    pos = 0

    def block(opener=None):
        nonlocal pos
        items = []
        while pos < len(lines):
            line = lines[pos].strip()
            pos += 1
            if not line:
                continue
            if line == "}":
                if opener is None:
                    sys.exit(f"{label} descriptor: unexpected closing brace at line {pos}")
                return items
            if line.endswith("{"):
                items.append((line[:-1].strip(), block(pos)))
            else:
                k, v = line.split(":", 1)
                items.append((k.strip(), v.strip()))
        if opener is not None:
            sys.exit(f"{label} descriptor: unclosed block opened at line {opener}")
        return items

    return block()


def dump(items, indent=0):
    out = []
    for k, v in items:
        if isinstance(v, list):
            out.append(" " * indent + k + " {")
            out += dump(v, indent + 2)
            out.append(" " * indent + "}")
        else:
            out.append(" " * indent + "%s: %s" % (k, v))
    return out


def get(items, key):
    return next((v for k, v in items if k == key), None)


def children(items, key):
    return [v for k, v in items if k == key]


added = []


def merge_enum(old, new, path):
    have = {get(v, "number"): get(v, "name") for v in children(new, "value")}
    names = {get(v, "name"): get(v, "number") for v in children(new, "value")}
    for v in children(old, "value"):
        num, name = get(v, "number"), get(v, "name")
        if name in names and names[name] != num:
            sys.exit("enum name conflict %s.%s: %s -> %s" % (path, name.strip('"'), num, names[name]))
        if num not in have:
            new.append(("value", v))
            added.append("enum value %s.%s" % (path, name))
        elif have[num] != name:
            sys.exit("enum number conflict %s %s" % (path, num))


def oneof_names(msg):
    return [get(o, "name") for o in children(msg, "oneof_decl")]


def order_synthetic_oneofs_last(msg):
    # A restored real oneof can be appended after a current proto3 optional
    # field's synthetic group. Move declarations and their indices together.
    groups = children(msg, "oneof_decl")
    synthetic = {int(get(f, "oneof_index")) for f in children(msg, "field")
                 if get(f, "proto3_optional") == "true"}
    order = sorted(range(len(groups)), key=lambda i: i in synthetic)
    if order == list(range(len(groups))):
        return
    index = {before: str(after) for after, before in enumerate(order)}
    declarations = iter(groups[i] for i in order)
    for i, (key, value) in enumerate(msg):
        if key == "oneof_decl":
            msg[i] = (key, next(declarations))
        elif key == "field":
            msg[i] = (key, [(k, index[int(v)] if k == "oneof_index" else v) for k, v in value])


def align_optional_groups(old, new):
    # The compiler invents a oneof for each proto3 optional field. A new
    # real field or oneof can change its spelling without changing presence.
    # Reserve both schemas' real symbols before restoring any legacy fields.
    reserved = set()
    synthetic = []
    for msg in (new, old):
        fields = children(msg, "field")
        groups = children(msg, "oneof_decl")
        by_index = {int(get(f, "oneof_index")): get(f, "name") for f in fields
                    if get(f, "proto3_optional") == "true"}
        for i, group in enumerate(groups):
            if i in by_index:
                synthetic.append((by_index[i], group))
            else:
                reserved.add(get(group, "name"))
        for kind in ("field", "nested_type", "enum_type"):
            reserved.update(get(item, "name") for item in children(msg, kind))
        for enum in children(msg, "enum_type"):
            reserved.update(get(v, "name") for v in children(enum, "value"))

    preferred = {}
    for field, group in synthetic:
        name = get(group, "name")
        if field not in preferred:
            candidate = name
            while candidate in reserved:
                candidate = '"X' + candidate[1:]
            preferred[field] = candidate
            reserved.add(candidate)
        group[group.index(("name", name))] = ("name", preferred[field])


def merge_message(old, new, path):
    align_optional_groups(old, new)
    new_fields = {get(f, "number"): f for f in children(new, "field")}
    new_numbers = {get(f, "name"): num for num, f in new_fields.items()}
    old_oneofs, new_oneofs = oneof_names(old), oneof_names(new)
    original_oneof_count = len(new_oneofs)
    for f in children(old, "field"):
        num, name = get(f, "number"), get(f, "name")
        if name in new_numbers and new_numbers[name] != num:
            sys.exit("field name conflict %s.%s: %s -> %s" % (path, name.strip('"'), num, new_numbers[name]))
        if num in new_fields:
            a = [(k, v) for k, v in f if k != "oneof_index"]
            b = [(k, v) for k, v in new_fields[num] if k != "oneof_index"]
            # Indices are local to a message; declaration reordering alone is safe.
            old_index = get(f, "oneof_index")
            new_index = get(new_fields[num], "oneof_index")
            old_group = old_oneofs[int(old_index)] if old_index is not None else None
            new_group = new_oneofs[int(new_index)] if new_index is not None else None
            if a != b or old_group != new_group:
                sys.exit("field conflict %s %s" % (path, num))
            continue
        f = list(f)
        oi = get(f, "oneof_index")
        if oi is not None:
            name = old_oneofs[int(oi)]
            if name not in new_oneofs:
                new_oneofs.append(name)
                # Keep indices stable during merging; reorder synthetic groups at the end.
                new.append(("oneof_decl", [("name", name)]))
            f = [(k, str(new_oneofs.index(name)) if k == "oneof_index" else v) for k, v in f]
        # A retained message may now contain only its name. In that case,
        # restore the first legacy field after the name instead of a missing field.
        last = max(i for i, (k, _) in enumerate(new) if k in ("name", "field"))
        # Protobuf requires fields belonging to the same oneof to be consecutive.
        group = get(f, "oneof_index")
        if group is not None:
            last = max((i for i, (k, v) in enumerate(new)
                        if k == "field" and get(v, "oneof_index") == group), default=last)
        new.insert(last + 1, ("field", f))
        added.append("field %s.%s" % (path, get(f, "name")))
    if len(new_oneofs) > original_oneof_count:
        order_synthetic_oneofs_last(new)
    merge_children(old, new, path)


def merge_children(old, new, path):
    # A message and an enum cannot share a type name in one scope.
    # Restoring an old type with the other kind would make the union unloadable.
    new_kinds = {get(v, "name"): k for k, v in new
                 if k in ("nested_type", "message_type", "enum_type")}
    for key, fn in (("nested_type", merge_message), ("message_type", merge_message), ("enum_type", merge_enum)):
        new_by = {get(v, "name"): v for v in children(new, key)}
        for v in children(old, key):
            name = get(v, "name")
            child = "%s.%s" % (path, name.strip('"'))
            if name in new_kinds and new_kinds[name] != key:
                sys.exit("type kind conflict %s: %s -> %s" % (child, key, new_kinds[name]))
            if name in new_by:
                fn(v, new_by[name], child)
            else:
                # place before oneof_decl/options to keep text proto order conventional
                idx = next((i for i, (k, _) in enumerate(new) if k in ("syntax",)), len(new))
                new.insert(idx, (key, v))
                added.append("%s %s" % (key, child))


old = parse(open(sys.argv[1]).read(), "old")
new = parse(open(sys.argv[2]).read(), "new")
new_files = {get(f, "name"): f for f in children(new, "file")}
for f in children(old, "file"):
    merge_children(f, new_files[get(f, "name")], get(f, "package").strip('"'))
print("\n".join(dump(new)))
for a in added:
    sys.stderr.write("retained " + a + "\n")
