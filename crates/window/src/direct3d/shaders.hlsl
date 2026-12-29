// egui's triangles: positions in points, colours premultiplied, blended as they are (no gamma
// conversion). Feature level 10, so DirectX 10 graphics cards work too. Compiled by hand (Windows
// SDK), as it hardly ever changes:
//   fxc /nologo /O3 /Qstrip_reflect /T vs_4_0 /E vs /Fo vs.bin shaders.hlsl
//   fxc /nologo /O3 /Qstrip_reflect /T ps_4_0 /E ps /Fo ps.bin shaders.hlsl
cbuffer Screen : register(b0) {
    float2 size; // of the window, in points
    float2 unused;
};

struct Pixel {
    float4 pos : SV_POSITION;
    float2 uv : TEXCOORD;
    float4 color : COLOR;
};

Pixel vs(float2 pos : POSITION, float2 uv : TEXCOORD, float4 color : COLOR) {
    Pixel p;
    p.pos = float4(pos.x / size.x * 2 - 1, 1 - pos.y / size.y * 2, 0, 1);
    p.uv = uv;
    p.color = color;
    return p;
}

Texture2D picture : register(t0);
SamplerState smooth : register(s0);

float4 ps(Pixel p) : SV_TARGET {
    return p.color * picture.Sample(smooth, p.uv);
}
