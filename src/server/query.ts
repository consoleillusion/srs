import type { Registry, RelationshipMeta, ResourceMeta } from './registry.ts'
import { badRequest } from './errors.ts'
import { nativeRegistry, queryEngine } from '../native/query.ts'

export type SortField =
  { field: string
  , direction: 'asc' | 'desc'
  }

export const FILTER_OPERATORS =
  ['eq', 'ne', 'gt', 'ge', 'lt', 'le', 'in', 'nin', 'contains', 'starts', 'ends', 'null']

/** One `filter[path.field][operator]=value` parameter, with its relationship path resolved. */
export type FilterField =
  { key: string
  /** The relationships followed from the requested resource, in order (empty for its own columns). */
  , path: { from: ResourceMeta, label: string, to: ResourceMeta }[]
  , field: string
  , operator: string
  , value: string
  }

export type ListQuery =
  { pageNumber: number
  , pageSize: number
  /** False when the client sent `page[total]=false`: no count, so no rows are read just to count them. */
  , total: boolean
  , sort: SortField[]
  , filters: FilterField[]
  , fields: Map<string, Set<string>>
  /** The relationships to include directly, the first step of each `include` path. */
  , include: string[]
  /** All `include` paths as a tree: `a.b` puts b under a. */
  , includeTree: IncludeTree
  }

/** Relationship labels to include, each with what to include through it. */
export type IncludeTree = Map<string, IncludeTree>

const MAX_INCLUDE_DEPTH = 3

const DEFAULT_PAGE_SIZE = 20
const MAX_PAGE_SIZE = 100

export { quote as quoteIdentifier } from '../db/views.ts'

/** List `name[inner]=value` query parameters as [key, inner, value]. */
const bracketed =
  (params: URLSearchParams, name: string) =>
    [...params].flatMap(([key, value]) => {
      const match = new RegExp(`^${name}\\[([^\\]]+)\\]$`).exec(key)
      return match ? [[key, match[1]!, value] as const] : []
    })

const integerParameter =
  ( params: URLSearchParams
  , name: string
  , fallback: number
  , min: number
  , max: number) => {
    const raw = params.get(name)
    if (raw === null) return fallback
    if (!/^\d+$/.test(raw))
      throw badRequest(`"${name}" must be a positive integer`, name)

    const value = Number(raw)
    if (value < min || value > max)
      throw badRequest(
        `"${name}" must be between ${min} and ${max}`, name)
    return value
  }

const parseSort =
  (params: URLSearchParams, resource: ResourceMeta) => {
    const raw = params.get('sort')
    if (raw === null) return []

    const allowed = new Set(resource.columns)
    const result: SortField[] = []

    for (const entry of raw.split(',')) {
      const item = entry.trim()
      if (item.length === 0)
        throw badRequest('"sort" contains an empty field', 'sort')

      const descending = item.startsWith('-')
      const field = descending ? item.slice(1) : item
      if (!allowed.has(field))
        throw badRequest(
          `Cannot sort by unknown field "${field}"`, 'sort')
      result.push({ field, direction: descending ? 'desc' : 'asc' })
    }

    return result
  }

/** Read filter[field]=value and filter[field][operator]=value parameters. */
const parseFilters =
  (params: URLSearchParams, resource: ResourceMeta, registry: Registry) => {
    const result: FilterField[] = []

    for (const [key, value] of params) {
      if (!key.startsWith('filter')) continue
      const match = /^filter\[([^\]]+)\](?:\[([^\]]+)\])?$/.exec(key)
      if (!match)
        throw badRequest(
          'Filters must look like filter[field]=value or filter[field][operator]=value', key)

      const [, name, operator = 'eq'] = match
      const labels = name!.split('.')
      const field = labels.pop()!
      if (labels.length > MAX_INCLUDE_DEPTH)
        throw badRequest(
          `Filter path "${name}" is deeper than ${MAX_INCLUDE_DEPTH} relationships`, key)

      const path: FilterField['path'] = []
      let target = resource
      for (const label of labels) {
        const relationship = target.relationships[label]
        const next = relationship && registry.get(relationship.type)
        if (!next)
          throw badRequest(
            `Unknown relationship "${label}" for resource "${target.type}"`, key)
        path.push({ from: target, label, to: next })
        target = next
      }
      if (!target.columns.includes(field))
        throw badRequest(`Cannot filter by unknown field "${name}"`, key)
      if (!FILTER_OPERATORS.includes(operator))
        throw badRequest(
          `Unknown filter operator "${operator}"; use one of ${FILTER_OPERATORS.join(', ')}`, key)
      result.push({ key, path, field, operator, value })
    }

    return result
  }

const parseFields =
  (params: URLSearchParams, registry: Registry) => {
    const fields = new Map<string, Set<string>>()

    for (const [key, type, value] of bracketed(params, 'fields')) {
      const resource = registry.get(type)
      if (!resource)
        throw badRequest(`Unknown resource type "${type}"`, key)

      const allowed = new Set<string>(
        [ ...resource.attributes
        , ...Object.keys(resource.relationships)
        ])
      const selected = new Set<string>()

      for (const entry of value.split(',')) {
        const field = entry.trim()
        if (field.length === 0) continue
        if (!allowed.has(field))
          throw badRequest(
            `Unknown field "${field}" for resource "${type}"`, key)
        selected.add(field)
      }

      fields.set(type, selected)
    }

    return fields
  }

/** Read `include=a,b.c` into a tree, checking every step names a relationship of the resource before it. */
const parseInclude =
  (params: URLSearchParams, resource: ResourceMeta, registry: Registry) => {
    const tree: IncludeTree = new Map()

    for (const entry of (params.get('include') ?? '').split(',')) {
      const path = entry.trim()
      if (path.length === 0) continue

      const labels = path.split('.')
      if (labels.length > MAX_INCLUDE_DEPTH)
        throw badRequest(
          `Include path "${path}" is deeper than ${MAX_INCLUDE_DEPTH} relationships`, 'include')

      let level = tree
      let from: ResourceMeta | undefined = resource
      for (const label of labels) {
        const relationship: RelationshipMeta | undefined = from?.relationships[label]
        if (!from || !relationship)
          throw badRequest(
            `Unknown relationship "${label}" for resource "${from?.type ?? path}"`, 'include')
        if (!level.has(label)) level.set(label, new Map())
        level = level.get(label)!
        from = registry.get(relationship.type)
      }
    }

    return tree
  }

/** Read a `true`/`false` query parameter, or the default when it is absent. */
const booleanParameter =
  (params: URLSearchParams, name: string, fallback: boolean) => {
    const value = params.get(name)
    if (value === null) return fallback
    if (value !== 'true' && value !== 'false')
      throw badRequest(`Query parameter "${name}" must be true or false`, name)
    return value === 'true'
  }

export const parseListQuery =
  ( params: URLSearchParams
  , resource: ResourceMeta
  , registry: Registry): ListQuery => {
    if (queryEngine === 'rust') return parseListQueryRust(params, resource, registry)
    const includeTree = parseInclude(params, resource, registry)
    return (
    { pageNumber:
        integerParameter(params, 'page[number]', 1, 1, 1_000_000)
    , pageSize:
        integerParameter(
          params, 'page[size]', DEFAULT_PAGE_SIZE, 1, MAX_PAGE_SIZE)
    , total: booleanParameter(params, 'page[total]', true)
    , sort: parseSort(params, resource)
    , filters: parseFilters(params, resource, registry)
    , fields: parseFields(params, registry)
    , include: [...includeTree.keys()]
    , includeTree
    })
  }

/** A list query as JSON for the Rust query compiler: resources by type, sets and maps as arrays and objects. */
export const listQueryToJson =
  (query: ListQuery) => {
    const tree = (level: IncludeTree): Record<string, unknown> =>
      Object.fromEntries([...level].map(([label, next]) => [label, tree(next)]))
    return (
      { pageNumber: query.pageNumber
      , pageSize: query.pageSize
      , total: query.total
      , sort: query.sort
      , filters:
          query.filters.map(x =>
            ({ ...x, path: x.path.map(hop => ({ from: hop.from.type, label: hop.label, to: hop.to.type })) }))
      , fields: Object.fromEntries([...query.fields].map(([type, names]) => [type, [...names]]))
      , include: query.include
      , includeTree: tree(query.includeTree)
      })
  }

type ListQueryJson = ReturnType<typeof listQueryToJson>

/** `parseListQuery` with the Rust query compiler. */
const parseListQueryRust =
  (params: URLSearchParams, resource: ResourceMeta, registry: Registry): ListQuery => {
    const result =
      JSON.parse(nativeRegistry(registry).parseListQuery(resource.type, JSON.stringify([...params]))) as
        { query?: ListQueryJson, error?: { detail: string, parameter: string } }
    if (result.error) throw badRequest(result.error.detail, result.error.parameter)
    const query = result.query!
    const tree = (level: Record<string, unknown>): IncludeTree =>
      new Map(Object.entries(level).map(([label, next]) => [label, tree(next as Record<string, unknown>)]))
    return (
      { pageNumber: query.pageNumber
      , pageSize: query.pageSize
      , total: query.total
      , sort: query.sort
      , filters:
          query.filters.map(x =>
            ({ ...x
            , path: x.path.map(hop => ({ from: registry.get(hop.from)!, label: hop.label, to: registry.get(hop.to)! }))
            }))
      , fields: new Map(Object.entries(query.fields).map(([type, names]) => [type, new Set(names)]))
      , include: query.include
      , includeTree: tree(query.includeTree)
      })
  }
