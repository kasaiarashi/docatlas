namespace Acme.AccessRules;

/// <summary>Demonstrates access rules for types and members.</summary>
public class AccessSample
{
    public int PublicProp { get; set; }
    protected int ProtectedProp { get; set; }
    protected internal int ProtectedInternalProp { get; set; }
    private protected int PrivateProtectedProp { get; set; }
    internal int InternalProp { get; set; }
    private int PrivateProp { get; set; }
    int DefaultPrivateProp { get; set; }

    public class PublicNested
    {
        public void Ping() {}
    }

    protected class ProtectedNested
    {
        public void Pong() {}
    }

    class DefaultPrivateNested
    {
        public void Hidden() {}
    }
}

/// <summary>Default top-level access is internal and is left out by default.</summary>
class DefaultInternalType
{
    public class NestedInsideExcluded
    {
        public void ShouldNotAppear() {}
    }
}

internal class ExplicitInternalType
{
    public void AlsoExcluded() {}
}

file class FileScopedType
{
    public void FilePrivate() {}
}

/// <summary>Interface members default to public.</summary>
public interface IService
{
    void Start();
    string Name { get; }
    private void Helper() {}
}
