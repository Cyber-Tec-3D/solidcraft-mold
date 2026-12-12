# Checks that SolidCraft can draw every entry's dialog: its rules for each field, from
# crates/ui-egui/src/plugin_menu.rs (`form`, `field`, `selection_field`). A field it can't draw
# (a choice of whole numbers, say) turns the whole dialog off with "This entry needs to be run
# from the agent or CLI". Usage: python3 tools/dialog_check.py plugin.json
import json,sys
m=json.load(open(sys.argv[1]))
ANN={"type","title","description","default","unit","x-unit","units","examples","$comment","deprecated",
     "x-solidcraft-visible-when","x-solidcraft-enabled-when","x-solidcraft-defaults","x-solidcraft-grant",
     "x-solidcraft-section","x-solidcraft-unit-from","x-solidcraft-help"}
SEL={"type","title","description","minItems","maxItems","items","$comment","deprecated","x-solidcraft-selection",
     "x-solidcraft-visible-when","x-solidcraft-enabled-when","x-solidcraft-section","x-solidcraft-help"}
bad=0
for e in m['runtime']['entries']:
    s=e['input_schema']
    for k in ["$ref","oneOf","anyOf","allOf","if","not"]:
        if k in s: print(e['name'],'schema has',k); bad+=1
    for key,p in s['properties'].items():
        t=p.get('type'); choice='enum' in p or 'oneOf' in p
        if t=='array':
            extra=set(p)-SEL
            if extra: print(e['name'],key,'array extra',extra); bad+=1
            continue
        allowed={('number',False):{"minimum","maximum","exclusiveMinimum","exclusiveMaximum","multipleOf"},
                 ('integer',False):{"minimum","maximum","exclusiveMinimum","exclusiveMaximum"},
                 ('boolean',False):set(),
                 ('string',True):{"enum","oneOf","minLength","maxLength","format"},
                 ('string',False):{"minLength","maxLength","format","x-solidcraft-font","x-solidcraft-choices"}}.get((t,choice))
        if allowed is None: print(e['name'],key,'unsupported type/choice',t,choice); bad+=1; continue
        extra=set(p)-ANN-allowed
        if extra: print(e['name'],key,'extra keys',extra); bad+=1
print('dialog problems:', bad)
sys.exit(1 if bad else 0)
