// The one record's unit / organisation crossing policy. The consumer supplies current,
// server-derived membership, publication and directed grant facts, never request-body claims.
// A deny wins over every permit. No permit follows from group membership alone.
forbid(principal, action, resource) when { context.denied || !context.role_allowed };
permit(principal, action, resource) when { context.same_unit };
permit(principal, action == Action::"read", resource) when {
    context.same_organisation && context.published
};
// Separate units of one organisation cannot use a grant to write or read unpublished data.
forbid(principal, action, resource) when {
    !context.same_unit && context.same_organisation &&
    (action != Action::"read" || !context.published)
};
permit(principal, action, resource) when {
    !context.same_organisation && context.granted
};
