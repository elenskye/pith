import { walk } from '../utils'

const children = node => node.children.filter(child => !child.getData('pithDetached'))
const positioned = node => node.getData('pithPosition')
const isUnderline = node => node.getData('pithUnderline')
const x = node => node.pithMotion?.x ?? node.left
const y = node => node.pithMotion?.y ?? node.top
const anchorY = node => y(node) + (isUnderline(node) ? node.height : node.height / 2)
const out = (node, side) => [x(node) + (side > 0 ? node.width : 0), anchorY(node)]
const into = (node, side) => [x(node) + (side < 0 ? node.width : 0), anchorY(node)]

function segment([ax, ay], [bx, by], elbow) {
  const dx = bx - ax
  if (!elbow) return `M${ax} ${ay} C${ax + dx * .55} ${ay} ${bx - dx * .55} ${by} ${bx} ${by}`
  const mx = ax + dx / 2
  const r = Math.min(7, Math.abs(by - ay) / 2, Math.abs(dx) / 2)
  const sy = Math.sign(by - ay)
  const sx = Math.sign(dx)
  return r < .5 ? `M${ax} ${ay} L${bx} ${by}` :
    `M${ax} ${ay} H${mx - sx * r} Q${mx} ${ay} ${mx} ${ay + sy * r} V${by - sy * r} Q${mx} ${by} ${mx + sx * r} ${by} H${bx}`
}

function brace(node, kids) {
  const [ax, ay] = out(node, 1)
  const ys = kids.map(child => anchorY(child))
  const y0 = Math.min(...ys), y1 = Math.max(...ys)
  const bx = Math.min(...kids.map(x)) - 10, tip = ax + 8, q = Math.min(7, (y1 - y0) / 4)
  const middle = Math.max(y0 + q * 2, Math.min(y1 - q * 2, ay))
  const stem = bx - q
  return `M${bx} ${y0} Q${stem} ${y0} ${stem} ${y0 + q} V${middle - q} Q${stem} ${middle} ${tip} ${middle} Q${stem} ${middle} ${stem} ${middle + q} V${y1 - q} Q${stem} ${y1} ${bx} ${y1}`
}

const place = (node, nx, ny) => {
  const position = positioned(node)
  node.left = position ? position.x - node.width / 2 : nx
  node.top = position ? position.y - node.height / 2 : ny
}

const childrenAuto = node => children(node).filter(child => !positioned(child))
const span = (layout, node, kids) => kids.reduce((sum, child) => sum + child.pithSpan, 0) +
  Math.max(0, kids.length - 1) * layout.getMarginY(node.layerIndex + 1)

function measureHorizontal(layout, node) {
  const kids = childrenAuto(node)
  kids.forEach(child => measureHorizontal(layout, child))
  node.pithSpan = Math.max(node.height, span(layout, node, kids))
}

function placeHorizontal(layout, node, sign) {
  const level = node.layerIndex + 1
  let top = node.top + node.height / 2 - span(layout, node, childrenAuto(node)) / 2
  const next = node.left + (sign > 0 ? node.width : 0) + sign * layout.getMarginX(level)
  for (const child of children(node)) {
    if (positioned(child)) measureHorizontal(layout, child)
    place(child, next - (sign < 0 ? child.width : 0), top + (child.pithSpan - child.height) / 2)
    if (!positioned(child)) top += child.pithSpan + layout.getMarginY(level)
    placeHorizontal(layout, child, sign)
  }
}

// 沿用库的三种排法。先排相连的子树，再摆放有独立坐标的游离主题。
export function layoutPithNative(layout, kind, callback) {
  layout.computedBaseValue()
  const root = layout.root
  const trees = [root]
  for (const tree of trees) {
    walk(tree, null, node => {
      node.pithIsland = tree !== root
      if (node.pithIsland) node.dir = undefined
      node.children = node.children.filter(child => {
        if (!child.getData('pithDetached')) return true
        trees.push(child)
        return false
      })
    })
  }
  if (kind === 'map') {
    layout.computedTopValue()
    layout.adjustTopValue()
  } else {
    layout.computedLeftTopValue()
    layout.adjustLeftTopValue()
  }
  const { pith } = layout.mindMap.opt
  const mirror = kind === 'fish' && pith.fishSide < 0
  walk(root, null, (node, parent) => {
    if (mirror) node.left = -node.left - node.width
    const { left, top } = node
    const offset = parent?.pithOffset
    place(node, left + (offset?.x ?? 0), top + (offset?.y ?? 0))
    node.pithOffset = { x: node.left - left, y: node.top - top }
  })
  trees.slice(1).forEach((node, index) => {
    place(node, root.left - node.width - pith.detachedX, root.top + (index + 1) * pith.detachedY)
    measureHorizontal(layout, node)
    placeHorizontal(layout, node, 1)
    node.parent.children.push(node)
  })
  callback(root)
}

// 沿用库的节点实例和缓存。游离主题独立排版，坐标以中心主题的中心为原点。
export function layoutPith(layout, kind, callback) {
  const map = layout.mindMap
  const detached = []
  walk(layout.renderer.renderTree, null, (data, parent, root, level, index, ancestors) => {
    const node = layout.createNode(data, parent, root, level, index, ancestors)
    if (node.getData('pithDetached')) detached.push(node)
  }, null, true, 0)
  const root = layout.root
  root.left = -root.width / 2
  root.top = -root.height / 2
  const sign = kind === 'left' ? -1 : 1
  const arrange = node => {
    if (kind === 'time') {
      let top = node.top + node.height + map.opt.pith.timeTop
      for (const child of children(node)) {
        measureHorizontal(layout, child)
        place(child, node.left + map.opt.pith.timeOffset, top + (child.pithSpan - child.height) / 2)
        if (!positioned(child)) top += child.pithSpan + map.opt.pith.timeGap
        placeHorizontal(layout, child, sign)
      }
    } else if (kind === 'org') {
      const { orgIndent, orgGap, orgFirstGap, orgStackGap } = map.opt.pith
      const colWidth = (child, depth) => Math.max(child.width + depth * orgIndent, ...childrenAuto(child).map(kid => colWidth(kid, depth + 1)))
      const columns = childrenAuto(node).map(child => colWidth(child, 0))
      const total = columns.reduce((sum, width) => sum + width, 0) + Math.max(0, columns.length - 1) * orgGap
      let left = node.left + (node.width - total) / 2, column = 0
      for (const child of children(node)) {
        place(child, left, node.top + node.height + layout.getMarginX(1))
        let top = child.top + child.height + orgFirstGap
        const stack = (parent, depth, origin) => {
          for (const item of children(parent)) {
            place(item, origin + orgIndent * depth, top)
            if (!positioned(item)) top += item.height + orgStackGap
            const previousTop = top
            if (positioned(item)) top = item.top + item.height + orgStackGap
            stack(item, positioned(item) ? 1 : depth + 1, positioned(item) ? item.left : origin)
            if (positioned(item)) top = previousTop
          }
        }
        stack(child, 1, child.left)
        if (!positioned(child)) left += columns[column++] + orgGap
      }
    } else {
      measureHorizontal(layout, node)
      placeHorizontal(layout, node, sign)
    }
  }
  arrange(root)
  detached.forEach((node, index) => {
    place(node, root.left - node.width - map.opt.pith.detachedX, root.top + (index + 1) * map.opt.pith.detachedY)
    arrange(node)
  })
  callback(root)
}

export function renderPithLine(node, kind) {
  const { pith } = node.mindMap.opt
  const kids = children(node)
  const paths = []
  const branch = (d, child = node, spine = false, tick = false) => paths.push({ d, child, spine, tick })
  const subtreeRoot = node.isRoot || node.getData('pithDetached')
  if (kind === 'time' && subtreeRoot && kids.length) {
    const sx = x(node) + pith.spineOffset
    branch(`M${sx} ${y(node) + node.height} V${Math.max(...kids.map(child => y(child) + child.height / 2))}`, node, true)
    for (const child of kids) {
      const cy = y(child) + child.height / 2, r = pith.tickRadius
      branch(`M${sx} ${cy} H${x(child)}`, child)
      branch(`M${sx-r} ${cy} a${r} ${r} 0 1 0 ${r*2} 0 a${r} ${r} 0 1 0 ${-r*2} 0 Z`, child, false, true)
    }
  } else if (kind === 'org') {
    for (const child of kids) {
      const bottom = y(node) + node.height
      if (subtreeRoot) {
        const rx = x(node) + node.width / 2, cx = x(child) + Math.min(child.width / 2, 40)
        const mid = bottom + (y(child) - bottom) / 2, sign = Math.sign(cx - rx)
        const r = Math.min(8, Math.abs(cx - rx) / 2, Math.abs(mid - bottom))
        branch(r < .5 || bottom > y(child) ? `M${rx} ${bottom} L${cx} ${y(child)}` :
          `M${rx} ${bottom} V${mid-r} Q${rx} ${mid} ${rx+sign*r} ${mid} H${cx-sign*r} Q${cx} ${mid} ${cx} ${mid+r} V${y(child)}`, child)
      } else {
        const lx = x(node) + 8, cy = anchorY(child), cx = x(child)
        const r = Math.min(6, Math.abs(cx - lx), Math.abs(cy - bottom))
        const sy = Math.sign(cy - bottom), sx = Math.sign(cx - lx)
        branch(`M${lx} ${bottom} V${cy-sy*r} Q${lx} ${cy} ${lx+sx*r} ${cy} H${cx}`, child)
      }
    }
  } else if (kind === 'brace' && kids.length > 1) {
    branch(brace(node, kids), subtreeRoot ? node : kids[0])
  } else if (kind === 'timeline' && !node.pithIsland && node.isRoot) {
    let previous = node
    for (const child of kids) {
      branch(segment([x(previous) + previous.width, y(previous) + previous.height / 2], [x(child), y(child) + child.height / 2], true), child, true)
      previous = child
    }
  } else if (kind === 'fish' && !node.pithIsland && node.isRoot && kids.length) {
    const side = pith.fishSide
    const [ax, ay] = out(node, side)
    const ribs = kids.map(child => {
      const cy = child.dir === 'top' ? y(child) + child.height : y(child)
      const cx = x(child) + (side < 0 ? child.width : 0)
      return { child, cx, cy, joint: cx - side * Math.abs(cy - ay) / pith.fishSlope }
    })
    const end = side > 0 ? Math.max(ax, ...ribs.map(rib => rib.joint)) : Math.min(ax, ...ribs.map(rib => rib.joint))
    branch(`M${ax} ${ay} H${end}`, node, true)
    ribs.forEach(({ child, cx, cy, joint }) => branch(`M${joint} ${ay} L${cx} ${cy}`, child))
  } else if ((kind === 'timeline' || kind === 'fish') && !node.pithIsland && kids.length) {
    const fish = kind === 'fish'
    const side = fish ? pith.fishSide : 1
    const lx = x(node) + node.width * (side < 0 ? 1 - pith.ribIndent : pith.ribIndent)
    const slant = fish && node.layerIndex === 1
    const start = slant
      ? y(node) + (node.dir === 'top' ? 0 : node.height)
      : y(node) + (anchorY(kids[0]) < y(node) ? 0 : node.height)
    const slope = slant ? (node.dir === 'top' ? -side : side) / pith.fishSlope : 0
    const low = Math.min(start, ...kids.map(anchorY)), high = Math.max(start, ...kids.map(anchorY))
    branch(`M${lx + (low - start) * slope} ${low} L${lx + (high - start) * slope} ${high}`)
    for (const child of kids) {
      const cy = anchorY(child)
      branch(`M${lx + (cy - start) * slope} ${cy} H${into(child, side)[0]}`, child)
    }
  } else {
    const logical = kind === 'right' || kind === 'left' || kind === 'map'
    kids.forEach(child => {
      const side = kind === 'left' || (kind === 'map' && !node.pithIsland && child.dir === 'left') ? -1 : 1
      branch(segment(out(node, side), into(child, side), logical && (child.getData('pithLine') ?? pith.line) === 'elbow'), child)
    })
  }
  while (node._lines.length > paths.length) node._lines.pop().remove()
  paths.forEach(({ d, child, spine, tick }, index) => {
    const line = node._lines[index] ?? (node._lines[index] = node.lineDraw.path())
    line.plot(d).fill(tick ? pith.page : 'none').stroke({
      color: spine ? pith.border : child.getData('lineColor') ?? pith.ink,
      width: spine ? pith.spineWidth : child.getData('lineWidth') ?? pith.lineWidth,
      linecap: 'round', opacity: spine ? 1 : .75
    }).attr('pointer-events', 'none')
  })
}
