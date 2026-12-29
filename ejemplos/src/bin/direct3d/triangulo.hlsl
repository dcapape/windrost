// Los sombreadores de `direct3d.exe`. Van también ya compilados, para probar por separado el dibujo
// y el compilador, que es `d3dcompiler_47.dll`. Para volver a hacerlo, con el SDK de Windows:
//
//   fxc /T vs_4_0 /E vertices /Fo vertices.bin triangulo.hlsl
//   fxc /T ps_4_0 /E pixeles /Fo pixeles.bin triangulo.hlsl

cbuffer Giro : register(b0)
{
    float2 giro;   // coseno y seno
    float2 escala;
};

struct Vertice
{
    float4 posicion : SV_Position;
    float4 color : COLOR;
};

Vertice vertices(uint numero : SV_VertexID)
{
    float2 puntos[3] = { float2(0, 0.7), float2(0.7, -0.6), float2(-0.7, -0.6) };
    float3 colores[3] = { float3(1, 0, 0), float3(0, 1, 0), float3(0, 0, 1) };
    float2 punto = puntos[numero];
    float2 girado = float2(
        punto.x * giro.x - punto.y * giro.y,
        punto.x * giro.y + punto.y * giro.x);
    Vertice salida;
    salida.posicion = float4(girado * escala, 0, 1);
    salida.color = float4(colores[numero], 1);
    return salida;
}

float4 pixeles(Vertice vertice) : SV_Target
{
    return vertice.color;
}
