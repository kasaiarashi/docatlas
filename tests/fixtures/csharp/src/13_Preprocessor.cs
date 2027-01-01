namespace Acme.Preproc;

public interface IBaseA {}
public interface IBaseB {}

/// <summary>All preprocessor branches are extracted.</summary>
public class PlatformApi
{
#if WINDOWS
    public void WindowsCall() {}
#elif LINUX
    public void LinuxCall() {}
#else
    public void FallbackCall() {}
#endif
}

#if NET8_OR_GREATER
public class SplitHeader : IBaseA
#else
public class SplitHeader : IBaseB
#endif
{
    public void Execute() {}
}
