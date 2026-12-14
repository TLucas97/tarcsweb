import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Vite already supplies Babel's parser through the workspace lockfile.
const packages = resolve('node_modules/.pnpm');
const babel = readdirSync(packages).find((name) => name.startsWith('@babel+parser@'));
const { parse } = await import(pathToFileURL(resolve(packages, babel, 'node_modules/@babel/parser/lib/index.js')));
const aliases = new Map();
const constants = new Map();
const output = new Map();
// Pairing's Rust payloads also own the defaults used by the UI.
const handwrittenPairTypes = new Set(['PairBrief', 'PairDraft', 'PairOpen', 'PairQuestion', 'PairRow']);
const pairFields = new Map([
  ['SessionSummaryPair', 'Pair'],
  ['ClientMessageOpenAccount', 'OpenAccount'],
  ['ClientMessagePairOpenRequestOpen', 'PairOpenOptions'],
  ['ClientMessagePairRetargetOpen', 'PairOpenOptions'],
]);
const pairEvents = new Set(['PairDraft', 'PairResult']);
const rustKeywords = new Set(['type', 'ref', 'where', 'move', 'loop', 'use', 'match', 'async', 'await', 'box', 'mod', 'struct', 'enum', 'fn', 'impl', 'in', 'as', 'for', 'return', 'final', 'try', 'gen', 'yield']);

for (const path of ['server/protocol.ts', 'server/runbar/types.ts', 'server/opencode/types.ts']) {
  const source = readFileSync(path, 'utf8');
  const { program } = parse(source, { sourceType: 'module', plugins: ['typescript'] });
  for (const statement of program.body) {
    const node = statement.declaration ?? statement;
    if (node.type === 'TSTypeAliasDeclaration') aliases.set(node.id.name, node);
    if (node.type === 'VariableDeclaration') {
      for (const item of node.declarations) {
        if (item.init?.type === 'TSAsExpression' && item.init.expression.type === 'ArrayExpression') {
          constants.set(item.id.name, item.init.expression.elements.flatMap((value) =>
            value.type === 'SpreadElement' ? constants.get(value.argument.name) : [value]));
        }
      }
    }
  }
}

const nodeType = (name) => ({ type: 'TSTypeReference', typeName: { name } });
const literal = (node) => node.literal?.value ?? node.value;
const words = (name) => name.replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2').replace(/([a-z0-9])([A-Z])/g, '$1 $2').split(/[^A-Za-z0-9]+/).filter(Boolean);
const variant = (name) => ({ '-': 'Remove', '+': 'Add', ' ': 'Context' })[name] ??
  words(name).map((word) => word[0].toUpperCase() + word.slice(1).toLowerCase()).join('');
const field = (name) => {
  const id = words(name).join('_').toLowerCase();
  return id === 'self' ? 'self_' : rustKeywords.has(id) ? `r#${id}` : id;
};
const quote = JSON.stringify;
const union = (types) => ({ type: 'TSUnionType', types });
const object = (members) => ({ type: 'TSTypeLiteral', members });
const isNull = (node) => ['TSNullKeyword', 'TSUndefinedKeyword'].includes(node.type);
const literals = (node) => (node.type === 'TSUnionType' ? node.types : [node]).map(literal);
const deref = (node) => aliases.get(node.typeName?.name)?.typeAnnotation ?? node;
const nameOf = (member) => member.key.name ?? member.key.value;
const withoutField = (node, key) => object(node.members.filter((member) => nameOf(member) !== key));

function shapes(node, context) {
  switch (node.type) {
    case 'TSTypeLiteral':
      return [node];
    case 'TSUnionType':
      return node.types.flatMap((part) => shapes(part, context));
    case 'TSIntersectionType':
      return node.types.reduce((left, right) => left.flatMap((a) => shapes(right, context)
        .map((b) => object([...new Map([...a.members, ...b.members].map((member) => [nameOf(member), member])).values()]))), [object([])]);
    case 'TSTypeReference': {
      const name = node.typeName.name;
      const args = node.typeArguments?.params ?? [];
      if (name === 'Partial' || name === 'Omit' || name === 'Extract') {
        const source = shapes(args[0], context);
        if (name === 'Partial') return source.map((item) => object(item.members.map((member) => ({ ...member, optional: true }))));
        if (name === 'Omit') return source.map((item) => object(item.members.filter((member) => !literals(args[1]).includes(nameOf(member)))));
        // The tag is whatever key Extract names: `type` for events, `kind` for tool details.
        const tag = nameOf(args[1].members[0]);
        const tags = literals(args[1].members[0].typeAnnotation.typeAnnotation);
        return source.filter((item) => literals(item.members.find((member) => nameOf(member) === tag).typeAnnotation.typeAnnotation).some((value) => tags.includes(value)));
      }
      if (aliases.has(name)) return shapes(deref(node), context);
      break;
    }
  }
  throw new Error(`Cannot expand ${node.type} in ${context}`);
}

function rustType(node, context, key = '') {
  switch (node.type) {
    case 'TSStringKeyword': return 'String';
    case 'TSBooleanKeyword': return 'bool';
    case 'TSNumberKeyword': return ['seq', 'afterSeq', 'before', 'older', 'lastActive'].includes(key) ? 'i64' : 'f64';
    case 'TSUnknownKeyword':
    case 'TSAnyKeyword': return 'Value';
    case 'TSLiteralType':
      if (typeof literal(node) === 'boolean') return `LiteralBool<${literal(node)}>`;
      if (typeof literal(node) === 'string') return emit(context, node);
      if (Number.isInteger(literal(node))) return `LiteralInt<${literal(node)}>`;
      break;
    case 'TSArrayType': return `Vec<${rustType(node.elementType, context + 'Item')}>`;
    case 'TSTupleType': return `(${node.elementTypes.map((item, at) => rustType(item, context + 'Field' + (at + 1))).join(', ')})`;
    case 'TSTypeReference': {
      const name = node.typeName.name;
      const args = node.typeArguments?.params ?? [];
      if (handwrittenPairTypes.has(name)) return `pairing::${name}`;
      if (name === 'Record') return `BTreeMap<${rustType(args[0], context + 'Key')}, ${rustType(args[1], context + 'Value')}>`;
      if (name === 'Partial' && deref(args[0]).typeName?.name === 'Record') return rustType(deref(args[0]), context, key);
      if (['Partial', 'Omit', 'Extract'].includes(name)) return emit(context, union(shapes(node, context)));
      if (!aliases.has(name) && !['V', 'RTCPeerConnectionState'].includes(name)) throw new Error(`Unknown type ${name} in ${context}`);
      return args.length ? `${name}<${args.map((arg) => rustType(arg, context)).join(', ')}>` : name;
    }
    case 'TSUnionType': {
      const types = node.types.filter((item) => !isNull(item));
      if (types.length !== node.types.length) {
        return `Option<${rustType(types.length === 1 ? types[0] : union(types), context, key)}>`;
      }
      if (types.length === 1) return rustType(types[0], context, key);
      return emit(context, node);
    }
    case 'TSIndexedAccessType': {
      if (node.objectType.type === 'TSTypeQuery') {
        return emit(context, union(constants.get(node.objectType.exprName.name).map((value) => ({ type: 'TSLiteralType', literal: value }))));
      }
      const source = shapes(node.objectType, context)[0];
      const member = source.members.find((member) => nameOf(member) === literal(node.indexType));
      return rustType(member.typeAnnotation.typeAnnotation, context, key);
    }
    case 'TSTypeLiteral':
    case 'TSIntersectionType': return emit(context, node);
  }
  throw new Error(`Unsupported ${node.type} in ${context}`);
}

function fields(node, context, visibility) {
  return node.members.map((member) => {
    if (member.type !== 'TSPropertySignature') throw new Error(`Unsupported member in ${context}`);
    const name = nameOf(member);
    const id = field(name);
    const node = member.typeAnnotation.typeAnnotation;
    const fieldContext = context + variant(name);
    const pairType = pairFields.get(fieldContext);
    const typeName = fieldContext === 'ClientMessageClaudeAccountEditPatch' ? 'ClaudeAccountPatch' : fieldContext;
    const rust = pairType ? `pairing::${pairType}` : rustType(node, typeName, name);
    const nullable = rust.startsWith('Option<');
    const attrs = [`rename = ${quote(name)}`];
    if (member.optional) {
      attrs.push('skip_serializing_if = "Option::is_none"');
      if (nullable) attrs.push('default', 'deserialize_with = "super::optional_nullable"');
    } else if (nullable) {
      attrs.push('deserialize_with = "Option::deserialize"');
    }
    return `#[serde(${attrs.join(', ')})]\n${visibility}${id}: ${member.optional ? `Option<${rust}>` : rust},`;
  }).join('\n');
}

function emit(name, node, parameters = '') {
  if (output.has(name)) return name;
  output.set(name, '');
  const defaults = name === 'ClaudeAccountPatch' ? ', Default' : '';
  const typed = `#[derive(Clone, Debug${defaults}, Deserialize, Serialize)]`;
  const body = (kind, parts) => `pub ${kind} ${name}${parameters} {\n${parts.join('\n')}\n}`;
  let code;
  const values = literals(node);
  if (values.every((value) => typeof value === 'string')) {
    const variants = values.map((value) => `#[serde(rename = ${quote(value)})]\n${variant(value)},`);
    const names = new Set(values.map(variant));
    let fallback = 'Unknown';
    while (names.has(fallback)) fallback += 'Value';
    const unknown = `#[serde(untagged)]\n${fallback}(String),`;
    if (name === 'Status') {
      code = `#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]\n${body('enum', [...variants.map((item) => item.endsWith('Idle,') ? '#[default]\n' + item : item), unknown])}`;
    } else {
      const order = ['Provider', 'HandoffPhase', 'LimitKey', 'BrowserTool', 'DesktopPart', 'ToolCategory'].includes(name) ? ', PartialOrd, Ord' : '';
      code = `#[derive(Clone, Debug, PartialEq, Eq${order}, Deserialize, Serialize)]\n${body('enum', [...variants, unknown])}`;
    }
  } else if (node.type === 'TSUnionType' || node.type === 'TSIntersectionType' || node.type === 'TSTypeLiteral') {
    const seqEvent = node.type === 'TSUnionType' && node.types.some((item) => item.typeName?.name === 'SeqEvent');
    const parts = seqEvent ? union(node.types.filter((item) => item.typeName?.name !== 'SeqEvent')) : node;
    if (name === 'UiNode') {
      code = `${typed}\n#[serde(untagged)]\n${body('enum', ['Text(String),', 'Element(UiElement),', 'Unknown(Value),'])}`;
    } else if (node.type === 'TSUnionType' && node.types.some((part) => ['TSNumberKeyword', 'TSStringKeyword', 'TSBooleanKeyword', 'TSLiteralType'].includes(part.type))) {
      const variants = node.types.map((part, index) => `Case${index + 1}(${rustType(part, name + 'Case' + (index + 1))}),`);
      code = `${typed}\n#[serde(untagged)]\n${body('enum', [...variants, 'Unknown(Value),'])}`;
    } else {
      const items = shapes(parts, name);
      const key = ['type', 'kind', 'state'].find((key) => items.length > 1 && items.every((item) =>
        item.members.some((member) => nameOf(member) === key && literals(member.typeAnnotation.typeAnnotation).every((value) => typeof value === 'string'))));
      if (key) {
        const variants = new Map();
        for (const item of items) {
          const tags = literals(item.members.find((member) => nameOf(member) === key).typeAnnotation.typeAnnotation);
          for (const tag of tags) {
            if (!variants.has(tag)) variants.set(tag, []);
            // SeqEvent flattens ServerEvent and takes `at` itself, so a variant's own `at` would never arrive.
            variants.get(tag).push(withoutField(name === 'ServerEvent' ? withoutField(item, 'at') : item, key));
          }
        }
        const entries = [...variants].map(([tag, entries]) => {
          const id = variant(tag);
          const prefix = `#[serde(rename = ${quote(tag)})]\n${id}`;
          if (key === 'type' && pairEvents.has(id)) return `${prefix}(pairing::${id}),`;
          return entries.length > 1 ? `${prefix}(${emit(name + id, union(entries))}),`
            : entries[0].members.length ? `${prefix} {\n${fields(entries[0], name + id, '')}\n},` : prefix + ',';
        });
        if (seqEvent) entries.push('#[serde(untagged)]\nEvent(SeqEvent),');
        entries.push('#[serde(untagged)]\nUnknown(Value),');
        code = `#[derive(Clone, Debug, Deserialize, Serialize)]\n#[serde(remote = "Self", tag = ${quote(key)})]\n${body('enum', entries)}\nwire_enum!(${name}${seqEvent ? ', sequence' : ''});`;
      } else if (items.length === 1) {
        code = `${typed}\n${body('struct', [fields(items[0], name, 'pub ')])}`;
      } else {
        const variants = items.map((item, index) => {
          const label = item.members.find((member) => nameOf(member) === 'error') ? 'Error' : `Case${index + 1}`;
          return `${label} {\n${fields(item, name + label, '')}\n},`;
        });
        if (name !== 'ServerMessageDirs' && name !== 'ServerMessageTree' && name !== 'ServerMessageTreeFound' && name !== 'ClientMessageRunSuggestion') variants.push('Unknown(Value),');
        code = `${typed}\n#[serde(untagged)]\n${body('enum', variants)}`;
      }
    }
  } else {
    code = `pub type ${name} = ${rustType(node, name + 'Value')};`;
  }
  output.set(name, code);
  return name;
}

for (const [name, alias] of aliases) {
  if (handwrittenPairTypes.has(name) || ['SeqEvent', 'TimedEvent'].includes(name)) continue;
  let node = alias.typeAnnotation;
  if (node.type === 'TSIndexedAccessType' && node.objectType.type === 'TSTypeQuery') {
    node = union(constants.get(node.objectType.exprName.name).map((literal) => ({ type: 'TSLiteralType', literal })));
  }
  if (name === 'ClaudeEffort') {
    node = union(deref(nodeType('Effort')).types.filter((item) => literal(item) !== 'ultra'));
  }
  if (name === 'ServerEvent' || name === 'RelayedEvent') node = union(shapes(node, name));
  if (node.type === 'TSUnionType' && !['ServerMessage', 'ClientMessage', 'UiNode'].includes(name)
    && node.types.some((item) => item.type === 'TSTypeReference') && !node.types.some(isNull)) {
    node = union(shapes(node, name));
  }
  const parameters = alias.typeParameters?.params.map((param) => param.default
    ? `${param.name.name} = ${rustType(param.default, name)}` : param.name.name).join(', ');
  emit(name, node, parameters ? `<${parameters}>` : '');
}

console.log('// Generated from server/protocol.ts and its wire imports by desktop/scripts/generate-protocol.mjs.');
console.log('use super::{LiteralBool, LiteralInt, RTCPeerConnectionState, SeqEvent, pairing};');
console.log('use serde::{Deserialize, Serialize};');
console.log('use serde_json::Value;');
console.log('use std::collections::BTreeMap;\n');
console.log([...output.values()].join('\n\n'));
