# The link check consumes the same verified SDK and wrapper as the QA app.
# It has no process entry or bootstrap export and is never staged or loaded.
if(NOT USE_SANDBOX OR NOT TARGET libcef_dll_wrapper)
  message(FATAL_ERROR "Engine link check requires the verified sandbox SDK")
endif()
set(native_dir "${CMAKE_CURRENT_LIST_DIR}/../../../../src-tauri/plugins/tao-browser/native")
add_subdirectory("${native_dir}" page)
set_target_properties(tao_browser_page PROPERTIES POSITION_INDEPENDENT_CODE ON)
add_library(tao_engine_check SHARED
  "${CMAKE_CURRENT_LIST_DIR}/engine_link.cc" $<TARGET_OBJECTS:tao_browser_page>)
target_compile_features(tao_engine_check PRIVATE cxx_std_20)
target_include_directories(tao_engine_check PRIVATE "${native_dir}" "${CEF_ROOT}")
target_compile_definitions(tao_engine_check PRIVATE CEF_USE_SANDBOX CEF_API_VERSION=${TAO_CEF_API})
target_link_libraries(tao_engine_check PRIVATE libcef_dll_wrapper ${CEF_STANDARD_LIBS})
set_target_properties(tao_engine_check PROPERTIES
  CXX_VISIBILITY_PRESET hidden VISIBILITY_INLINES_HIDDEN YES)
if(WIN32)
  set_target_properties(tao_browser_page tao_engine_check PROPERTIES MSVC_RUNTIME_LIBRARY MultiThreaded)
  target_compile_definitions(tao_engine_check PRIVATE UNICODE _UNICODE NOMINMAX)
  target_link_libraries(tao_engine_check PRIVATE "${CEF_LIB_RELEASE}")
  target_link_options(tao_engine_check PRIVATE /guard:cf /DYNAMICBASE /NXCOMPAT)
  add_executable(windows_readiness "${CMAKE_CURRENT_LIST_DIR}/windows_readiness_test.cc")
  target_include_directories(windows_readiness PRIVATE "${native_dir}")
  target_compile_features(windows_readiness PRIVATE cxx_std_20)
  target_compile_options(windows_readiness PRIVATE /EHsc /W4 /WX /utf-8)
  add_test(NAME windows_network_readiness COMMAND windows_readiness)
elseif(APPLE)
  target_link_options(tao_engine_check PRIVATE -Wl,-undefined,error)
else()
  target_link_libraries(tao_engine_check PRIVATE libcef_lib)
  target_link_options(tao_engine_check PRIVATE -Wl,-z,defs)
endif()
if(NOT WIN32)
  # CEF redirects native libraries to the app's Release directory. Keep
  # this probe outside the staged surface, with a deterministic location.
  set_target_properties(tao_engine_check PROPERTIES
    LIBRARY_OUTPUT_DIRECTORY_RELEASE "${CMAKE_CURRENT_BINARY_DIR}/link-check")
endif()
