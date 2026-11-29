export function bounds(points) {
    if (!points.length)
        throw new RangeError("标注没有坐标。");
    let left = points[0].x, right = left, bottom = points[0].y, top = bottom;
    for (const { x, y } of points) {
        left = Math.min(left, x);
        right = Math.max(right, x);
        bottom = Math.min(bottom, y);
        top = Math.max(top, y);
    }
    return { x: left, y: bottom, width: right - left, height: top - bottom };
}
export function compactPlan(plan) {
    return {
        ...(plan.pages !== undefined && { pages: plan.pages }),
        ...(plan.add?.length && { add: plan.add }),
        ...(plan.remove?.length && { remove: plan.remove }),
        ...(plan.fill?.length && { fill: plan.fill }),
        ...(plan.objects?.length && { objects: plan.objects }),
        ...(plan.redact?.length && { redact: plan.redact }),
        ...(plan.outline !== undefined && { outline: plan.outline }),
        ...(plan.info !== undefined && { info: plan.info }),
    };
}
