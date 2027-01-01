using System;

namespace Acme.Attributes;

/// <summary>Attribute-driven deprecation and audience gating.</summary>
[InternalApi]
public class LegacyService
{
    [Obsolete]
    public void BareObsolete() {}

    [Obsolete("Use RunAsync instead.")]
    public void MessageObsolete() {}

    [System.ObsoleteAttribute("Removed soon.", true)]
    public void FullAttributeName() {}

    /// <summary>Promoted to public audience via attribute.</summary>
    [PublicApiAttribute]
    public void PromotedMethod() {}

    /// <summary>Inherits internal audience from LegacyService.</summary>
    public void InheritedInternal() {}
}

/// <summary>Default public type with an engine-only member.</summary>
public class MixedService
{
    public void PublicMethod() {}

    [EngineOnlyFeature]
    public void RestrictedMethod() {}
}
