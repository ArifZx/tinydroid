#version 450
layout(location = 0) in vec3 colour;
layout(location = 0) out vec4 outColour;
layout(set = 0, binding = 0) uniform sampler2D t;
// squares of the texture all over the triangle, whose middle stays white so that a test can find it
void main() { outColour = length(colour - vec3(1.0 / 3.0)) < 0.2 ? vec4(1.0) : texture(t, gl_FragCoord.xy / 128.0); }
