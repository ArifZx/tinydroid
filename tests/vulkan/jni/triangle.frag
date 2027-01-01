#version 450
layout(location = 0) in vec3 colour;
layout(location = 0) out vec4 outColour;
// the middle of the triangle is white, so that a test can find it
void main() { outColour = vec4(colour + vec3(max(0.0, 1.0 - 3.0 * length(colour - vec3(1.0 / 3.0)))), 1.0); }
