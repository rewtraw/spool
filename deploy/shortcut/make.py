# Makes grab-with-spool.shortcut: python3 deploy/shortcut/make.py unsigned.shortcut, then
# shortcuts sign --mode anyone -i unsigned.shortcut -o web/public/grab-with-spool.shortcut
# (on a Mac). It holds no key: the phone asks for it, and the address, when it is added.

import plistlib, sys
K,A,C,N,E,G="A1B2C3D4-0000-4000-8000-000000000001","A1B2C3D4-0000-4000-8000-000000000002","A1B2C3D4-0000-4000-8000-000000000003","A1B2C3D4-0000-4000-8000-000000000004","A1B2C3D4-0000-4000-8000-000000000005","A1B2C3D4-0000-4000-8000-000000000006"
O="￼"
def out(uuid,name): return {"Type":"ActionOutput","OutputUUID":uuid,"OutputName":name}
def tokens(s, atts): return {"Value":{"string":s,"attachmentsByRange":{f"{{{i}, 1}}":a for i,a in atts}},"WFSerializationType":"WFTextTokenString"}
def plain(s): return {"Value":{"string":s},"WFSerializationType":"WFTextTokenString"}
def att(a): return {"Value":a,"WFSerializationType":"WFTextTokenAttachment"}
def field(k,v): return {"WFItemType":0,"WFKey":plain(k),"WFValue":v}
def dic(items): return {"Value":{"WFDictionaryFieldValueItems":items},"WFSerializationType":"WFDictionaryFieldValue"}
acts=[
 {"WFWorkflowActionIdentifier":"is.workflow.actions.gettext","WFWorkflowActionParameters":{"UUID":K,"WFTextActionText":""}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.gettext","WFWorkflowActionParameters":{"UUID":A,"WFTextActionText":"http://casper:7979"}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.downloadurl","WFWorkflowActionParameters":{"UUID":C,
   "WFURL":tokens(O+"/api/videos",[(0,out(A,"Text"))]),"WFHTTPMethod":"POST","WFHTTPBodyType":"JSON","ShowHeaders":True,
   "WFHTTPHeaders":dic([field("X-Api-Key",tokens(O,[(0,out(K,"Text"))]))]),
   "WFJSONValues":dic([field("url",tokens(O,[(0,{"Type":"ExtensionInput"})]))])}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.getvalueforkey","WFWorkflowActionParameters":{"UUID":N,"WFGetDictionaryValueType":"Value","WFDictionaryKey":"name","WFInput":att(out(C,"Contents of URL"))}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.conditional","WFWorkflowActionParameters":{"GroupingIdentifier":G,"WFControlFlowMode":0,"WFCondition":100,"WFInput":{"Type":"Variable","Variable":att(out(N,"Dictionary Value"))}}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.notification","WFWorkflowActionParameters":{"WFNotificationActionTitle":"Spool is getting it","WFNotificationActionBody":tokens(O,[(0,out(N,"Dictionary Value"))])}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.conditional","WFWorkflowActionParameters":{"GroupingIdentifier":G,"WFControlFlowMode":1}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.getvalueforkey","WFWorkflowActionParameters":{"UUID":E,"WFGetDictionaryValueType":"Value","WFDictionaryKey":"error","WFInput":att(out(C,"Contents of URL"))}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.notification","WFWorkflowActionParameters":{"WFNotificationActionTitle":"Spool could not get it","WFNotificationActionBody":tokens(O,[(0,out(E,"Dictionary Value"))])}},
 {"WFWorkflowActionIdentifier":"is.workflow.actions.conditional","WFWorkflowActionParameters":{"GroupingIdentifier":G,"WFControlFlowMode":2}},
]
wf={"WFWorkflowClientVersion":"2607.0.2","WFWorkflowMinimumClientVersion":900,"WFWorkflowMinimumClientVersionString":"900",
 "WFWorkflowIcon":{"WFWorkflowIconStartColor":4282601983,"WFWorkflowIconGlyphNumber":61440},
 "WFWorkflowTypes":["ActionExtension"],"WFWorkflowHasShortcutInputVariables":True,
 "WFWorkflowInputContentItemClasses":["WFURLContentItem","WFSafariWebPageContentItem","WFStringContentItem"],
 "WFWorkflowNoInputBehavior":{"Name":"WFWorkflowNoInputBehaviorGetClipboard","Parameters":{}},
 "WFWorkflowOutputContentItemClasses":[],"WFWorkflowActions":acts,
 "WFWorkflowImportQuestions":[
  {"ActionIndex":0,"Category":"Parameter","ParameterKey":"WFTextActionText","DefaultValue":"","Text":"Spool's key. Copy it in Spool under Settings, People, Phone shortcut."},
  {"ActionIndex":1,"Category":"Parameter","ParameterKey":"WFTextActionText","DefaultValue":"http://casper:7979","Text":"Spool's address, as it is opened on this phone."}]}
plistlib.dump(wf,open(sys.argv[1],"wb"),fmt=plistlib.FMT_BINARY)
